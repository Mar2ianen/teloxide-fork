//! Explicit cleanup for a command that the caller has already handled.

use teloxide_core::requests::Requester;

use crate::types::Message;

/// The result of a command that completed without an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandCompletion<T> {
    /// The command's intended effect was applied.
    Applied(T),
    /// The command completed without applying its effect.
    NoChange(T),
}

/// Try to delete the command message once after an explicit application.
///
/// Call this from the terminal endpoint of your command, after the business
/// operation, for example downstream of
/// `filter_message().filter_command::<C>()`. The caller must pass the command
/// message itself, not a reply target.
///
/// This function does not parse commands or interpret routing outcomes.
/// `NoChange`, business errors and ephemeral messages are not deleted.
/// Deletion errors are logged without changing the business outcome.
/// The attempt is per invocation, not deduplicated across deliveries.
pub async fn cleanup_command_on_success<B: Requester, T, E>(
    bot: &B,
    message: &Message,
    outcome: Result<CommandCompletion<T>, E>,
) -> Result<CommandCompletion<T>, E> {
    if matches!(&outcome, Ok(CommandCompletion::Applied(_)))
        && message.ephemeral_message_id.is_none()
        && bot.delete_message(message.chat.id, message.id).await.is_err()
    {
        log::warn!("Failed to delete a completed command message");
    }
    outcome
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::{Arc, Mutex},
    };

    use super::*;
    use crate::Bot;

    fn message() -> Message {
        serde_json::from_str(
            r#"{"message_id":5042,"date":0,"chat":{"id":-1001,"type":"supergroup","title":"test"},"text":"/test"}"#,
        )
        .unwrap()
    }

    struct TestServer {
        url: String,
        stop: Arc<std::sync::atomic::AtomicBool>,
        join: Option<std::thread::JoinHandle<()>>,
    }

    impl Drop for TestServer {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            if let Some(join) = self.join.take() {
                let _ = join.join();
            }
        }
    }

    fn spawn_server(
        events: Arc<Mutex<Vec<String>>>,
        status: u16,
        body: &'static str,
    ) -> TestServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let join = std::thread::spawn(move || {
            while !stopped.load(std::sync::atomic::Ordering::Relaxed) {
                let mut stream = match listener.accept() {
                    Ok((stream, _)) => stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                        continue;
                    }
                    Err(error) => panic!("test listener failed: {error}"),
                };
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).ok();
                let mut buf = Vec::new();
                let mut chunk = [0_u8; 4096];
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                loop {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            buf.extend_from_slice(&chunk[..n]);
                            let text = String::from_utf8_lossy(&buf);
                            if let Some(header_end) = text.find("\r\n\r\n") {
                                let content_length = text[..header_end]
                                    .lines()
                                    .find_map(|line| {
                                        line.to_ascii_lowercase()
                                            .strip_prefix("content-length:")
                                            .and_then(|v| v.trim().parse::<usize>().ok())
                                    })
                                    .unwrap_or(0);
                                if buf.len() >= header_end + 4 + content_length {
                                    break;
                                }
                            }
                            if std::time::Instant::now() > deadline {
                                break;
                            }
                        }
                    }
                }
                let request = String::from_utf8_lossy(&buf).into_owned();
                let first_line = request.lines().next().unwrap_or("").to_owned();
                let req_body = request.split("\r\n\r\n").nth(1).unwrap_or("").to_owned();
                events.lock().unwrap().push(format!("http:{first_line} body:{req_body}"));
                let status_text = if status == 200 { "OK" } else { "ERR" };
                let response = format!(
                    "HTTP/1.1 {status} {status_text}\r\nContent-Type: \
                     application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        TestServer { url: format!("http://{addr}"), stop, join: Some(join) }
    }

    #[tokio::test]
    async fn applied_returns_original_payload_and_attempts_once_even_on_cleanup_error() {
        for (status, body) in [
            (200, r#"{"ok":true,"result":true}"#),
            (400, r#"{"ok":false,"error_code":400,"description":"Bad Request"}"#),
        ] {
            let events = Arc::new(Mutex::new(Vec::new()));
            let server = spawn_server(Arc::clone(&events), status, body);
            let bot = Bot::new("123:test").set_api_url(server.url.parse().unwrap());
            let payload = Arc::new("business result");
            let outcome = cleanup_command_on_success::<_, _, ()>(
                &bot,
                &message(),
                Ok(CommandCompletion::Applied(Arc::clone(&payload))),
            )
            .await;
            let Ok(CommandCompletion::Applied(actual)) = outcome else {
                panic!("expected original Applied result")
            };
            assert!(Arc::ptr_eq(&actual, &payload));
            let requests = events.lock().unwrap();
            assert_eq!(requests.len(), 1);
            let request = &requests[0];
            assert!(request.to_ascii_lowercase().contains("/deletemessage "), "{request}");
            assert!(request.contains(r#""chat_id":-1001"#), "{request}");
            assert!(request.contains(r#""message_id":5042"#), "{request}");
        }
    }

    #[tokio::test]
    async fn not_applied_error_and_ephemeral_preserve_outcome_without_request() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let server = spawn_server(Arc::clone(&events), 200, r#"{"ok":true,"result":true}"#);
        let bot = Bot::new("123:test").set_api_url(server.url.parse().unwrap());
        let mut message = message();
        let error = Arc::new("business error");
        let outcome =
            cleanup_command_on_success::<_, (), _>(&bot, &message, Err(Arc::clone(&error))).await;
        assert!(Arc::ptr_eq(&outcome.unwrap_err(), &error));
        assert_eq!(
            cleanup_command_on_success::<_, _, ()>(
                &bot,
                &message,
                Ok(CommandCompletion::NoChange(7))
            )
            .await,
            Ok(CommandCompletion::NoChange(7))
        );
        message.ephemeral_message_id = Some(99);
        assert_eq!(
            cleanup_command_on_success::<_, _, ()>(
                &bot,
                &message,
                Ok(CommandCompletion::Applied(42))
            )
            .await,
            Ok(CommandCompletion::Applied(42))
        );
        assert!(events.lock().unwrap().is_empty());
    }
}
