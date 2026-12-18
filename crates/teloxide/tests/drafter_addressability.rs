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
    StatusThenRichBackend, StatusThenTextBackend, TelegramSendOptions,
};
use teloxide_core::{
    types::{BusinessConnectionId, ChatId, InputRichMessage, Message, MessageId},
    Bot,
};
use tokio::sync::oneshot;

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
        Self::launch_with_delete_error(message_ids, false)
    }

    fn launch_with_delete_error(message_ids: &'static [i32], delete_error: bool) -> (Bot, Self) {
        Self::launch_inner(message_ids, delete_error, None)
    }

    fn launch_with_pending_final() -> (Bot, Self, oneshot::Receiver<()>, oneshot::Receiver<()>) {
        let (accepted, reached) = oneshot::channel();
        let (closed, disconnected) = oneshot::channel();
        let (bot, journal) = Self::launch_inner(&[17], false, Some((accepted, closed)));
        (bot, journal, reached, disconnected)
    }

    fn launch_inner(
        message_ids: &'static [i32],
        delete_error: bool,
        mut pause_final: Option<(oneshot::Sender<()>, oneshot::Sender<()>)>,
    ) -> (Bot, Self) {
        let client_timeout = if pause_final.is_some() { 20 } else { 3 };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let (stop, signal) = mpsc::channel();
        let task = thread::spawn(move || {
            let mut calls = Vec::new();
            let mut pending_final: Option<(TcpStream, oneshot::Sender<()>)> = None;
            while matches!(signal.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                if let Some((stream, _)) = &mut pending_final {
                    let closed = match stream.read(&mut [0_u8; 1]) {
                        Ok(0) => true,
                        Ok(_) => panic!("unexpected bytes after complete final request"),
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => false,
                        Err(err) if err.kind() == std::io::ErrorKind::ConnectionReset => true,
                        Err(err) => panic!("pending final request: {err}"),
                    };
                    if closed {
                        let (_, signal) = pending_final.take().unwrap();
                        let _ = signal.send(());
                    }
                }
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
                if calls.len() == 1 {
                    if let Some((accepted, closed)) = pause_final.take() {
                        stream.set_nonblocking(true).unwrap();
                        calls.push(call);
                        pending_final = Some((stream, closed));
                        accepted.send(()).unwrap();
                        continue;
                    }
                }
                let id = message_ids.get(calls.len()).copied().unwrap_or(72);
                let result = if call.method == "DeleteMessage" {
                    json!(true)
                } else {
                    json!({
                        "message_id": id, "date": 1700000000,
                        "chat": {"id": 1, "type": "private", "first_name": "Test"},
                        "text": "wire receipt",
                    })
                };
                let (status, body) = if delete_error && call.method == "DeleteMessage" {
                    (
                        "400 Bad Request",
                        json!({
                            "ok": false, "error_code": 400, "description": "Bad Request: message can't be deleted"
                        }),
                    )
                } else {
                    ("200 OK", json!({"ok": true, "result": result}))
                };
                let body = body.to_string();
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: \
                     {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
                .unwrap();
                calls.push(call);
            }
            calls
        });
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(client_timeout))
            .build()
            .unwrap();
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
        let method = if index == 1 { "SendRichMessage" } else { "SendMessage" };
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
                ["SendMessage", "EditMessageText", "EditMessageText"]
            }
            1 => {
                addressable(RichEditInPlaceBackend::new(bot, ChatId(1)), rich, rich).await;
                ["SendRichMessage", "EditMessageText", "EditMessageText"]
            }
            2 => {
                addressable(StatusThenTextBackend::new(bot, ChatId(1)), text, text).await;
                ["SendMessage", "EditMessageText", "SendMessage"]
            }
            3 => {
                addressable(StatusThenRichBackend::new(bot, ChatId(1)), text, rich).await;
                ["SendMessage", "EditMessageText", "SendRichMessage"]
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

const BUSINESS_FIXTURE: &str = "offline-business";

fn has_business_field(call: &Call, expected: Option<&str>) -> bool {
    if let Ok(value) = serde_json::from_slice::<Value>(&call.body) {
        return match expected {
            Some(id) => value["business_connection_id"].as_str() == Some(id),
            None => value.get("business_connection_id").is_none(),
        };
    }
    let body = String::from_utf8_lossy(&call.body);
    let name = "name=\"business_connection_id\"";
    match expected {
        Some(id) => body.contains(&format!("{name}\r\n\r\n{id}\r\n")),
        None => !body.contains(name),
    }
}

async fn business_final<
    B: DrafterBackend<
        Error: std::fmt::Debug,
        Output = Message,
        SegmentOutput = Message,
        Preview = String,
    >,
>(
    mut backend: B,
    payload: B::Final,
    commit: bool,
    cleanup_fails: bool,
) {
    backend.update_outcome(text("ordinary preview")).await.unwrap();
    let result = if commit {
        backend.commit_segment_outcome(&payload).await.unwrap()
    } else {
        backend.finish_outcome(&payload).await.unwrap()
    };
    let DrafterTerminalOutcome::Acknowledged(result) = result else {
        panic!("expected an addressable final receipt");
    };
    assert_eq!(result.id, MessageId(17));
    assert!(backend.prepare_cleanup_after_delivery());
    backend.cleanup_after_delivery().await.unwrap();
    assert_eq!(
        backend.take_cleanup_failure().map(|failure| failure.message_id),
        cleanup_fails.then_some(MessageId(17))
    );
    // A failed best-effort cleanup cannot be redirected by final options.
    backend.cleanup_after_delivery().await.unwrap();
}

#[tokio::test]
async fn business_final_never_redirects_status_preview_cleanup_with_the_same_id() {
    for (rich_final, commit, cleanup_fails) in [false, true].into_iter().flat_map(|rich_final| {
        [false, true].into_iter().flat_map(move |commit| {
            [false, true].into_iter().map(move |fails| (rich_final, commit, fails))
        })
    }) {
        let (bot, journal) = Journal::launch_with_delete_error(&[17, 17], cleanup_fails);
        let options = TelegramSendOptions::default()
            .business_connection_id(BusinessConnectionId(BUSINESS_FIXTURE.to_owned()));
        if rich_final {
            business_final(
                StatusThenRichBackend::new(bot, ChatId(1)).final_send_options(options),
                rich("final"),
                commit,
                cleanup_fails,
            )
            .await;
        } else {
            business_final(
                StatusThenTextBackend::new(bot, ChatId(1)).final_send_options(options),
                text("final"),
                commit,
                cleanup_fails,
            )
            .await;
        }
        let calls = journal.finish();
        let final_method = if rich_final { "SendRichMessage" } else { "SendMessage" };
        assert_eq!(
            calls.iter().map(|call| call.method.as_str()).collect::<Vec<_>>(),
            ["SendMessage", final_method, "DeleteMessage"]
        );
        assert!(has_business_field(&calls[0], None));
        assert!(has_business_field(&calls[1], Some(BUSINESS_FIXTURE)));
        assert!(has_business_field(&calls[2], None) && calls[2].targets(17));
    }
}

async fn cancel_after_business_request<B>(
    backend: B,
    payload: B::Final,
    commit: bool,
    reached: oneshot::Receiver<()>,
    disconnected: oneshot::Receiver<()>,
) where
    B: DrafterBackend<Preview = String, Error: std::fmt::Debug>,
{
    let (mut drafter, sink) = Drafter::snapshots(
        backend,
        InProcessRateLimiter::default(),
        DraftConfig {
            request_timeout: Duration::from_secs(20),
            terminal_timeout: Duration::from_secs(20),
            ..DraftConfig::default()
        },
    )
    .unwrap();
    let revision = sink.push(text("ordinary status")).unwrap();
    assert_eq!(drafter.flush().await.unwrap(), revision);

    let expiry = Duration::from_secs(5);
    // Keep the terminal future off the test stack; the full debug build has
    // substantially larger request futures than the minimal feature build.
    if commit {
        {
            let future = Box::pin(drafter.commit_segment(payload));
            tokio::select! {
                _ = future => panic!("commit completed before a response"),
                signal = tokio::time::timeout(expiry, reached) => signal.unwrap().unwrap(),
            }
        }
        // Keep the owner alive: dropping only the caller future cancels the worker's
        // commit.
        tokio::time::timeout(expiry, disconnected).await.unwrap().unwrap();
        assert!(matches!(
            tokio::time::timeout(expiry, drafter.flush()).await.unwrap(),
            Err(DraftFlushError::WorkerStopped)
        ));
    } else {
        {
            let future = Box::pin(drafter.finish(payload));
            tokio::select! {
                _ = future => panic!("finish completed before a response"),
                signal = tokio::time::timeout(expiry, reached) => signal.unwrap().unwrap(),
            }
        }
        // finish owns the drafter; cancellation drops it without invoking explicit
        // abort cleanup.
        tokio::time::timeout(expiry, disconnected).await.unwrap().unwrap();
    }
}

async fn cancelled_business_final_case<B>(
    build: impl FnOnce(Bot, TelegramSendOptions) -> B,
    payload: B::Final,
    commit: bool,
    final_method: &str,
) where
    B: DrafterBackend<Preview = String, Error: std::fmt::Debug>,
{
    let (bot, journal, reached, disconnected) = Journal::launch_with_pending_final();
    let options = TelegramSendOptions::default()
        .business_connection_id(BusinessConnectionId(BUSINESS_FIXTURE.to_owned()));
    cancel_after_business_request(build(bot, options), payload, commit, reached, disconnected)
        .await;
    let calls = journal.finish();
    assert_eq!(
        calls.iter().map(|call| call.method.as_str()).collect::<Vec<_>>(),
        ["SendMessage", final_method]
    );
    assert!(has_business_field(&calls[0], None));
    assert!(has_business_field(&calls[1], Some(BUSINESS_FIXTURE)));
}

fn text_status(bot: Bot, options: TelegramSendOptions) -> StatusThenTextBackend<Bot> {
    StatusThenTextBackend::new(bot, ChatId(1)).final_send_options(options)
}

fn rich_status(bot: Bot, options: TelegramSendOptions) -> StatusThenRichBackend<Bot> {
    StatusThenRichBackend::new(bot, ChatId(1)).final_send_options(options)
}

#[tokio::test]
async fn cancelled_business_text_finish() {
    cancelled_business_final_case(text_status, text("business final"), false, "SendMessage").await;
}

#[tokio::test]
async fn cancelled_business_text_commit() {
    cancelled_business_final_case(text_status, text("business final"), true, "SendMessage").await;
}

#[tokio::test]
async fn cancelled_business_rich_finish() {
    cancelled_business_final_case(rich_status, rich("business final"), false, "SendRichMessage")
        .await;
}

#[tokio::test]
async fn cancelled_business_rich_commit() {
    cancelled_business_final_case(rich_status, rich("business final"), true, "SendRichMessage")
        .await;
}

async fn abort_preview<B: DrafterBackend<Error: std::fmt::Debug>>(
    mut backend: B,
    preview: B::Preview,
    expect_abort_error: bool,
) {
    backend.update_outcome(preview).await.unwrap();
    assert_eq!(backend.preview_message_id(), Some(MessageId(17)));
    assert!(backend.abort_request_possible());
    assert_eq!(backend.abort().await.is_err(), expect_abort_error);
}

#[tokio::test]
async fn nonzero_preview_abort_has_no_business_fallback_on_delete_error() {
    for index in 0..4 {
        for delete_fails in [false, true] {
            let (bot, journal) = Journal::launch_with_delete_error(&[17], delete_fails);
            match index {
                0 => {
                    abort_preview(
                        StatusThenTextBackend::new(bot, ChatId(1)),
                        text("preview"),
                        delete_fails,
                    )
                    .await
                }
                1 => {
                    abort_preview(
                        StatusThenRichBackend::new(bot, ChatId(1)),
                        text("preview"),
                        delete_fails,
                    )
                    .await
                }
                // Edit-in-place deletion is explicitly best-effort.
                2 => {
                    abort_preview(
                        EditInPlaceBackend::new(bot, ChatId(1))
                            .abort_policy(EditAbortPolicy::DeletePreviewBestEffort),
                        text("preview"),
                        false,
                    )
                    .await
                }
                3 => {
                    abort_preview(
                        RichEditInPlaceBackend::new(bot, ChatId(1))
                            .abort_policy(EditAbortPolicy::DeletePreviewBestEffort),
                        rich("preview"),
                        false,
                    )
                    .await
                }
                _ => unreachable!(),
            }
            let calls = journal.finish();
            let send = if index == 3 { "SendRichMessage" } else { "SendMessage" };
            assert_eq!(
                calls.iter().map(|call| call.method.as_str()).collect::<Vec<_>>(),
                [send, "DeleteMessage"]
            );
            assert!(has_business_field(&calls[0], None));
            assert!(has_business_field(&calls[1], None) && calls[1].targets(17));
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
        Err(DraftCommitError::AcceptedWithoutId)
    ));
    assert!(matches!(
        drafter.finish(text("snapshot B")).await,
        Err(DraftFinishError::AcceptedWithoutId)
    ));
    let calls = journal.finish();
    assert_eq!(calls.iter().map(|call| call.method.as_str()).collect::<Vec<_>>(), ["SendMessage"]);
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
    assert_eq!(calls.iter().map(|call| call.method.as_str()).collect::<Vec<_>>(), ["SendMessage"]);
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
