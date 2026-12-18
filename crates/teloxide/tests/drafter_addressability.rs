#![cfg(all(feature = "drafter", not(target_arch = "wasm32")))]

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    thread::{self, JoinHandle},
    time::Duration,
};

use serde_json::{json, Value};
use telorite::drafter::{
    DeliveryCertainty, DraftCommitError, DraftConfig, DraftFinishError, DraftFlushError, Drafter,
    DrafterBackend, DrafterCapabilities, DrafterErrorClass, DrafterErrorDisposition, DrafterMode,
    DrafterOperation, DrafterTerminalOutcome, EditAbortPolicy, EditInPlaceBackend,
    InProcessRateLimiter, PreviewAck, PreviewOutcome, RichEditInPlaceBackend,
    StatusThenRichBackend, StatusThenTextBackend,
};
use teloxide_core::{
    types::{ChatId, InputRichMessage, Message, MessageId},
    Bot,
};

struct Call {
    method: String,
    body: Vec<u8>,
}

impl Call {
    fn targets(&self, id: i32) -> bool {
        if let Ok(value) = serde_json::from_slice::<Value>(&self.body) {
            return value["message_id"].as_i64() == Some(i64::from(id));
        }
        let field = format!("name=\"message_id\"\r\n\r\n{id}\r\n");
        self.body.windows(field.len()).any(|part| part == field.as_bytes())
    }
}

struct Journal {
    stop: mpsc::Sender<()>,
    task: JoinHandle<Vec<Call>>,
}

impl Journal {
    fn launch(message_ids: &'static [i32]) -> (Bot, Self) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let (stop, signal) = mpsc::channel();
        let task = thread::spawn(move || {
            let mut calls = Vec::new();
            while matches!(signal.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                let (mut stream, _) = match listener.accept() {
                    Ok(value) => value,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                    Err(error) => panic!("loopback fixture accept: {error}"),
                };
                stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                stream.set_write_timeout(Some(Duration::from_secs(3))).unwrap();
                let call = read_call(&stream);
                let id = message_ids.get(calls.len()).copied().unwrap_or(72);
                let result = if call.method == "deleteMessage" {
                    json!(true)
                } else {
                    json!({
                        "message_id": id, "date": 1700000000,
                        "chat": {"id": 1, "type": "private", "first_name": "Test"},
                        "text": "wire receipt",
                    })
                };
                let body = json!({"ok": true, "result": result}).to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
                     {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
                .unwrap();
                calls.push(call);
            }
            calls
        });
        let client =
            reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(3)).build().unwrap();
        (
            Bot::with_client("123:offline", client)
                .set_api_url(format!("http://{address}").parse().unwrap()),
            Self { stop, task },
        )
    }

    fn finish(self) -> Vec<Call> {
        self.stop.send(()).unwrap();
        self.task.join().unwrap()
    }
}

fn read_call(stream: &TcpStream) -> Call {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    assert_ne!(reader.read_line(&mut line).unwrap(), 0);
    let path = line.split_whitespace().nth(1).unwrap();
    let method = path.rsplit('/').next().unwrap().to_owned();
    let mut length = None;
    loop {
        line.clear();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("Content-Length") {
                length = Some(value.trim().parse::<usize>().unwrap());
            }
        }
    }
    let mut body = vec![0; length.expect("fixture request must have Content-Length")];
    reader.read_exact(&mut body).unwrap();
    Call { method, body }
}

async fn accepted_without_target<B: DrafterBackend<Error: std::fmt::Debug>>(
    mut backend: B,
    preview: impl Fn(&str) -> B::Preview,
    final_payload: impl Fn(&str) -> B::Final,
) {
    // Successful ordinary send without an addressable target (e.g. scheduled).
    assert_eq!(backend.preview_message_id(), None);
    assert!(matches!(
        backend.update_outcome(preview("snapshot A")).await.unwrap(),
        PreviewOutcome::AcceptedWithoutId
    ));
    assert_eq!(backend.preview_message_id(), None);
    for snapshot in ["snapshot A", "snapshot B"] {
        assert!(matches!(
            backend.update_outcome(preview(snapshot)).await.unwrap(),
            PreviewOutcome::AcceptedWithoutId
        ));
    }
    // The response acknowledged A, not this changed snapshot. Neither
    // terminal operation may claim B was delivered or submit it again.
    let changed = final_payload("snapshot B");
    assert!(matches!(
        backend.commit_segment_outcome(&changed).await.unwrap(),
        DrafterTerminalOutcome::AcceptedWithoutId
    ));
    assert!(matches!(
        backend.finish_outcome(&changed).await.unwrap(),
        DrafterTerminalOutcome::AcceptedWithoutId
    ));
    assert!(!backend.cleanup_after_delivery_possible());
    assert!(!backend.abort_request_possible());
    backend.cleanup_after_delivery().await.unwrap();
    backend.abort().await.unwrap();
}

fn text(input: &str) -> String {
    input.to_owned()
}

fn rich(input: &str) -> InputRichMessage {
    InputRichMessage::html(input)
}

#[tokio::test]
async fn accepted_without_id_blocks_new_mutations_in_every_ordinary_preview_backend() {
    for index in 0..4 {
        let (bot, journal) = Journal::launch(&[0]);
        match index {
            0 => {
                accepted_without_target(
                    EditInPlaceBackend::new(bot, ChatId(1))
                        .abort_policy(EditAbortPolicy::DeletePreviewBestEffort),
                    text,
                    text,
                )
                .await
            }
            1 => {
                accepted_without_target(
                    RichEditInPlaceBackend::new(bot, ChatId(1))
                        .abort_policy(EditAbortPolicy::DeletePreviewBestEffort),
                    rich,
                    rich,
                )
                .await
            }
            2 => {
                accepted_without_target(StatusThenTextBackend::new(bot, ChatId(1)), text, text)
                    .await
            }
            3 => {
                accepted_without_target(StatusThenRichBackend::new(bot, ChatId(1)), text, rich)
                    .await
            }
            _ => unreachable!(),
        }
        let calls = journal.finish();
        let method = if index == 1 { "sendRichMessage" } else { "sendMessage" };
        assert_eq!(calls.iter().map(|call| call.method.as_str()).collect::<Vec<_>>(), [method]);
    }
}

async fn addressable<B: DrafterBackend<Error: std::fmt::Debug, Output = Message>>(
    mut backend: B,
    preview: impl Fn(&str) -> B::Preview,
    final_payload: impl Fn(&str) -> B::Final,
) {
    assert_eq!(backend.preview_message_id(), None);
    assert!(matches!(
        backend.update_outcome(preview("snapshot A")).await.unwrap(),
        PreviewOutcome::Acknowledged
    ));
    assert_eq!(backend.preview_message_id(), Some(MessageId(17)));
    assert!(matches!(
        backend.update_outcome(preview("snapshot B")).await.unwrap(),
        PreviewOutcome::Acknowledged
    ));
    assert!(matches!(
        backend.finish_outcome(&final_payload("snapshot C")).await.unwrap(),
        DrafterTerminalOutcome::Acknowledged(_)
    ));
}

#[tokio::test]
async fn nonzero_preview_id_keeps_edit_and_status_finish_routes_distinct() {
    for index in 0..4 {
        let (bot, journal) = Journal::launch(&[17, 17, 17]);
        let expected = match index {
            0 => {
                addressable(EditInPlaceBackend::new(bot, ChatId(1)), text, text).await;
                ["sendMessage", "editMessageText", "editMessageText"]
            }
            1 => {
                addressable(RichEditInPlaceBackend::new(bot, ChatId(1)), rich, rich).await;
                ["sendRichMessage", "editMessageText", "editMessageText"]
            }
            2 => {
                addressable(StatusThenTextBackend::new(bot, ChatId(1)), text, text).await;
                ["sendMessage", "editMessageText", "sendMessage"]
            }
            3 => {
                addressable(StatusThenRichBackend::new(bot, ChatId(1)), text, rich).await;
                ["sendMessage", "editMessageText", "sendRichMessage"]
            }
            _ => unreachable!(),
        };
        let calls = journal.finish();
        assert_eq!(calls.iter().map(|call| call.method.as_str()).collect::<Vec<_>>(), expected);
        assert!(calls[1].targets(17), "{index}");
        if index < 2 {
            assert!(calls[2].targets(17), "{index}");
        }
    }
}

#[tokio::test]
async fn flush_distinguishes_accepted_revision_from_a_subsequent_unsent_revision() {
    let (bot, journal) = Journal::launch(&[0]);
    let (mut drafter, sink) = Drafter::snapshots(
        EditInPlaceBackend::new(bot, ChatId(1)),
        InProcessRateLimiter::default(),
        DraftConfig::default(),
    )
    .unwrap();

    let accepted = sink.push(text("snapshot A")).unwrap();
    assert!(matches!(
        drafter.flush().await,
        Err(DraftFlushError::AcceptedWithoutId { accepted_revision }) if accepted_revision == accepted
    ));
    assert!(matches!(
        drafter.flush().await,
        Err(DraftFlushError::AcceptedWithoutId { accepted_revision }) if accepted_revision == accepted
    ));
    assert_ne!(sink.push(text("snapshot B")).unwrap(), accepted);
    assert!(matches!(drafter.flush().await, Err(DraftFlushError::PreviewDisabled)));
    assert!(matches!(
        drafter.commit_segment(text("snapshot B")).await,
        Err(DraftCommitError::AcceptedWithoutId { .. })
    ));
    assert!(matches!(
        drafter.finish(text("snapshot B")).await,
        Err(DraftFinishError::AcceptedWithoutId { .. })
    ));
    let calls = journal.finish();
    assert_eq!(calls.iter().map(|call| call.method.as_str()).collect::<Vec<_>>(), ["sendMessage"]);
    let json: Value = serde_json::from_slice(&calls[0].body).unwrap();
    assert_eq!(json["text"], "snapshot A");
}

#[tokio::test]
async fn first_terminal_send_can_be_acknowledged_without_an_addressable_message() {
    let (bot, journal) = Journal::launch(&[0]);
    let mut backend = EditInPlaceBackend::new(bot, ChatId(1));
    let outcome = backend.finish_outcome(&text("first and only final")).await.unwrap();
    let DrafterTerminalOutcome::Acknowledged(message) = outcome else {
        panic!("this operation itself sent the terminal request");
    };
    assert_eq!(message.id, MessageId(0));
    let calls = journal.finish();
    assert_eq!(calls.iter().map(|call| call.method.as_str()).collect::<Vec<_>>(), ["sendMessage"]);
}

struct LegacyBackend;

impl DrafterBackend for LegacyBackend {
    type Preview = String;
    type Final = String;
    type SegmentOutput = String;
    type Output = String;
    type Error = std::io::Error;

    fn capabilities(&self) -> DrafterCapabilities {
        DrafterCapabilities {
            mode: DrafterMode::EditInPlace,
            expires_without_refresh: false,
            supports_draft_thinking: false,
            supports_rich_preview: false,
        }
    }

    async fn update(&mut self, _: String) -> Result<PreviewAck, Self::Error> {
        Ok(PreviewAck)
    }

    async fn commit_segment(&mut self, payload: &String) -> Result<String, Self::Error> {
        Ok(payload.clone())
    }

    async fn finish(&mut self, payload: &String) -> Result<String, Self::Error> {
        Ok(payload.clone())
    }

    async fn abort(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    fn classify_error(&self, _: DrafterOperation, _: &Self::Error) -> DrafterErrorDisposition {
        DrafterErrorDisposition {
            class: DrafterErrorClass::Permanent,
            delivery: DeliveryCertainty::Unknown,
        }
    }
}

#[tokio::test]
async fn legacy_backend_without_preview_id_keeps_its_declared_acknowledgement() {
    let (mut drafter, sink) =
        Drafter::snapshots(LegacyBackend, InProcessRateLimiter::default(), DraftConfig::default())
            .unwrap();
    let revision = sink.push(text("snapshot A")).unwrap();
    assert_eq!(drafter.flush().await.unwrap(), revision);
    assert_eq!(drafter.commit_segment(text("segment")).await.unwrap(), "segment");
    assert_eq!(drafter.finish(text("final")).await.unwrap(), "final");
}
