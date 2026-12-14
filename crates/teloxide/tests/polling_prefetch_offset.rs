//! Regression test for audit candidate B6R-01 (maintainer-triaged P0,
//! docs/audit/candidates.md): the polling stream must not issue the next
//! `getUpdates` request with an offset frozen before the buffered batch
//! has been delivered to the consumer. Every drained batch must be
//! delivered exactly once, and the request offset must be
//! `last_delivered_update_id + 1` (Telegram getUpdates contract:
//! "recalculate offset after each server response").

mod support;

use std::{io::Write, time::Duration};

use futures::{Stream, StreamExt};
use serde_json::{json, Value};
use support::read_http_request;
use teloxide::{
    prelude::*,
    update_listeners::{AsUpdateStream, Polling, UpdateListener},
};
use tokio::net::TcpListener;

struct Exchange {
    offset: i64,
    graceful: bool,
    ids: Vec<u32>,
}

async fn serve(listener: TcpListener, exchanges: Vec<Exchange>) {
    for (index, exchange) in exchanges.into_iter().enumerate() {
        let (socket, _) = listener.accept().await.unwrap();
        let mut socket = socket.into_std().unwrap();
        socket.set_nonblocking(false).unwrap();
        tokio::task::spawn_blocking(move || {
            socket.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
            let raw = read_http_request(&mut socket);
            let (head, body) = std::str::from_utf8(&raw).unwrap().split_once("\r\n\r\n").unwrap();
            assert!(head.starts_with("POST /bot123:offline/GetUpdates "), "{head}");
            let body: Value = serde_json::from_str(body).unwrap();
            assert_eq!(body["offset"], json!(exchange.offset), "request {}", index + 1);
            if exchange.graceful {
                assert_eq!(body.get("limit"), Some(&json!(1)), "request {}", index + 1);
            }
            let updates: Vec<Value> = exchange
                .ids
                .iter()
                .map(|id| json!({"update_id": id, "future_update": {}}))
                .collect();
            let response = json!({"ok": true, "result": updates}).to_string();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
                 {}\r\nConnection: close\r\n\r\n{response}",
                response.len()
            )
            .unwrap();
        })
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn drained_batch_is_delivered_once_and_next_request_uses_delivered_watermark() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let url = format!("http://{addr}").parse().unwrap();
    let mut polling = Polling::builder(Bot::new("123:offline").set_api_url(url))
        .backoff_strategy(|_| Duration::ZERO)
        .build();

    let exchanges = vec![
        Exchange { offset: 0, graceful: false, ids: vec![10, 11] },
        // After the consumer has drained [10, 11], the next request must
        // confirm up to 11: offset 12. A prefetch issued with the stale
        // offset 0 redelivers the batch (audit B6R-01).
        Exchange { offset: 12, graceful: false, ids: vec![12] },
        Exchange { offset: 13, graceful: true, ids: vec![] },
    ];

    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(serve(listener, exchanges), async {
            let token = polling.stop_token();
            let mut stream = Box::pin(polling.as_stream());
            assert_eq!(stream.next().await.unwrap().unwrap().id.0, 10);
            assert_eq!(stream.next().await.unwrap().unwrap().id.0, 11);
            assert_eq!(stream.next().await.unwrap().unwrap().id.0, 12);
            token.stop();
            assert!(stream.next().await.is_none(), "graceful stop ends the stream");
        });
    })
    .await
    .expect("scripted request sequence completes");
}

/// Randomized state-machine test (audit B6R-01 protocol): a fake Telegram
/// server with real `getUpdates` offset semantics (returns updates with
/// id >= offset) and a scripted fault schedule (empty batches, a 429, a
/// dropped connection), driven against a consumer that randomly drains,
/// recreates the stream mid-buffer, or stops. Invariants: delivery is
/// strictly increasing and duplicate-free, request offsets never regress,
/// and no offset ever acknowledges an undelivered update.
#[tokio::test]
async fn randomized_polling_never_redelivers_or_acknowledges_ahead() {
    use std::sync::{Arc, Mutex};

    // Update ids with gaps, generated deterministically.
    let mut ids = Vec::new();
    let mut next_id = 100u32;
    let mut seed = 0x1234_5678u64;
    let mut rand = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    while ids.len() < 30 {
        ids.push(next_id);
        next_id += 1 + (rand() % 3) as u32;
    }
    let total = ids.len();

    // (offset, updates_returned, failed_or_dropped, graceful_shutdown_ack)
    type Seen = (i64, usize, bool, bool);
    let offsets_seen: Arc<Mutex<Vec<Seen>>> = Arc::new(Mutex::new(Vec::new()));
    let server_offsets = offsets_seen.clone();
    let server_ids = ids.clone();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();

    // Fake server: request script by index (0-based, graceful ack last):
    // batch sizes [3, empty, 2, 429, 4, drop, rest, ...].
    let server = async move {
        let mut step = 0usize;
        loop {
            let (socket, _) = listener.accept().await.unwrap();
            let mut socket = socket.into_std().unwrap();
            socket.set_nonblocking(false).unwrap();
            let step_now = step;
            step += 1;
            let seen = server_offsets.clone();
            let all = server_ids.clone();
            let graceful = tokio::task::spawn_blocking(move || {
                socket.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
                let raw = read_http_request(&mut socket);
                let (head, body) =
                    std::str::from_utf8(&raw).unwrap().split_once("\r\n\r\n").unwrap();
                assert!(head.starts_with("POST /bot123:offline/GetUpdates "), "{head}");
                let body: Value = serde_json::from_str(body).unwrap();
                let offset = body["offset"].as_i64().unwrap();
                let limit = body.get("limit").and_then(Value::as_u64).unwrap_or(100) as usize;
                let graceful = limit == 1 && body.get("timeout").and_then(Value::as_u64) == Some(0);
                let batch = |n: usize| -> Vec<Value> {
                    all.iter()
                        .filter(|id| i64::from(**id) >= offset)
                        .take(n.min(limit))
                        .map(|id| json!({"update_id": id, "future_update": {}}))
                        .collect()
                };
                let mut respond = |status: &str, payload: Value| {
                    let response = payload.to_string();
                    write!(
                        socket,
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: \
                         {}\r\nConnection: close\r\n\r\n{response}",
                        response.len()
                    )
                    .unwrap();
                };
                let record = |returned: usize, failed: bool| {
                    seen.lock().unwrap().push((offset, returned, failed, graceful));
                };
                match step_now {
                    0 => {
                        let b = batch(3);
                        record(b.len(), false);
                        respond("200 OK", json!({"ok": true, "result": b}));
                    }
                    1 => {
                        record(0, false);
                        respond("200 OK", json!({"ok": true, "result": []}));
                    }
                    2 => {
                        let b = batch(2);
                        record(b.len(), false);
                        respond("200 OK", json!({"ok": true, "result": b}));
                    }
                    3 => {
                        record(0, true);
                        respond(
                            "429 Too Many Requests",
                            json!({"ok": false, "error_code": 429, "description": "Too Many Requests: offline fixture", "parameters": {"retry_after": 0}}),
                        );
                    }
                    4 => {
                        let b = batch(4);
                        record(b.len(), false);
                        respond("200 OK", json!({"ok": true, "result": b}));
                    }
                    5 => {
                        record(0, true);
                    } // dropped connection (ambiguous transport outcome)
                    _ => {
                        let b = batch(100);
                        record(b.len(), false);
                        respond("200 OK", json!({"ok": true, "result": b}));
                    }
                }
            });
            let _ = graceful.await;
        }
    };

    let url = format!("http://{addr}").parse().unwrap();
    let mut polling = Polling::builder(Bot::new("123:offline").set_api_url(url))
        .backoff_strategy(|_| Duration::ZERO)
        .build();

    let client = async {
        let mut delivered: Vec<u32> = Vec::new();
        let mut token = polling.stop_token();
        let mut stream = Box::pin(polling.as_stream());
        let mut guard = 0usize;
        while delivered.len() < total {
            guard += 1;
            assert!(guard < 500, "client loop must make progress");
            match rand() % 10 {
                // Occasionally recreate the stream mid-buffer: buffered
                // but undelivered updates must be redelivered exactly
                // once via the watermark, never acked early.
                0 => {
                    drop(stream);
                    drop(token);
                    token = polling.stop_token();
                    stream = Box::pin(polling.as_stream());
                }
                _ => match tokio::time::timeout(Duration::from_secs(5), stream.next()).await {
                    Ok(Some(Ok(upd))) => {
                        assert!(
                            delivered.last().is_none_or(|last| upd.id.0 > *last),
                            "delivery must be strictly increasing, got {} after {:?}",
                            upd.id.0,
                            delivered.last()
                        );
                        delivered.push(upd.id.0);
                    }
                    Ok(Some(Err(err))) => {
                        // Scripted transport faults (429 / drop) surface
                        // as poll errors; the stream must recover.
                        let _ = err;
                    }
                    Ok(None) => break,
                    Err(_) => panic!("polling stream stalled"),
                },
            }
        }
        token.stop();
        while let Some(item) = stream.next().await {
            if let Ok(upd) = item {
                assert!(
                    delivered.last().is_none_or(|last| upd.id.0 > *last),
                    "post-stop delivery must stay increasing"
                );
                delivered.push(upd.id.0);
            }
        }
        assert_eq!(delivered, ids, "every update delivered exactly once, in order");
    };

    let server_handle = tokio::spawn(server);
    let outcome = tokio::time::timeout(Duration::from_secs(30), client).await;
    server_handle.abort();
    outcome.expect("randomized polling scenario completes");

    let seen = offsets_seen.lock().unwrap();
    assert!(!seen.is_empty(), "server must have seen requests");
    assert_eq!(seen[0].0, 0, "first request starts at offset 0");
    // Normal (non-graceful) requests: offsets never regress, and an
    // offset may repeat only when the previous response delivered
    // nothing new (empty batch or transport/API failure). Repeating an
    // offset after a delivering response is exactly the stale-prefetch
    // double-delivery mutant (audit B6R-01) and must be caught here
    // even when the consumer-side duplicate check is masked by
    // stream recreation timing.
    let normal: Vec<(i64, usize, bool)> = seen
        .iter()
        .filter(|(_, _, _, graceful)| !graceful)
        .map(|(off, returned, failed, _)| (*off, *returned, *failed))
        .collect();
    for pair in normal.windows(2) {
        let (prev_off, prev_returned, _prev_failed) = pair[0];
        let (off, _, _) = pair[1];
        assert!(off >= prev_off, "offsets never regress: {normal:?}");
        assert!(
            off != prev_off || prev_returned == 0,
            "offset {prev_off} repeated after delivering {prev_returned} updates (stale prefetch \
             double delivery): {normal:?}"
        );
        assert!(
            off == 0 || ids.contains(&((off - 1) as u32)),
            "offset {off} must acknowledge exactly a delivered update: {normal:?}"
        );
    }
}

// ---- Controlled-Requester variant (maintainer review): the get_updates
// future's completion is gated by the test. `result_taken` is set
// synchronously inside the very poll that hands the ready result to the
// stream (the buffering poll), so the test can drop the stream after
// buffering and before the first yield — deterministically, single
// task, no cross-thread timing.

use teloxide::{payloads::GetUpdates, requests::Requester, types::Update, RequestError};

struct Gate {
    open: std::sync::atomic::AtomicBool,
    result_taken: std::sync::atomic::AtomicBool,
}

struct GatedBot {
    inner: Bot,
    gate: std::sync::Arc<Gate>,
}

struct GatedGetUpdates {
    inner: <Bot as Requester>::GetUpdates,
    gate: std::sync::Arc<Gate>,
}

struct GatedSend {
    // Box-pinned: the inner Send future is not Unpin under every
    // feature combination, so `Pin::new(&mut inner)` does not compile
    // with `--all-features`.
    inner: std::pin::Pin<Box<<<Bot as Requester>::GetUpdates as Request>::Send>>,
    gate: std::sync::Arc<Gate>,
    taken: bool,
}

impl std::future::Future for GatedSend {
    type Output = Result<Vec<Update>, RequestError>;

    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        if !self.gate.open.load(std::sync::atomic::Ordering::SeqCst) {
            cx.waker().wake_by_ref();
            return std::task::Poll::Pending;
        }
        if self.taken {
            return std::task::Poll::Pending;
        }
        match std::future::Future::poll(self.inner.as_mut(), cx) {
            std::task::Poll::Ready(result) => {
                self.taken = true;
                self.gate.result_taken.store(true, std::sync::atomic::Ordering::SeqCst);
                std::task::Poll::Ready(result)
            }
            std::task::Poll::Pending => std::task::Poll::Pending,
        }
    }
}

impl teloxide::requests::HasPayload for GatedGetUpdates {
    type Payload = GetUpdates;

    fn payload_mut(&mut self) -> &mut Self::Payload {
        self.inner.payload_mut()
    }

    fn payload_ref(&self) -> &Self::Payload {
        self.inner.payload_ref()
    }
}

impl std::future::IntoFuture for GatedGetUpdates {
    type Output = Result<Vec<Update>, RequestError>;
    type IntoFuture = GatedSend;

    fn into_future(self) -> Self::IntoFuture {
        self.send()
    }
}

impl Request for GatedGetUpdates {
    type Err = RequestError;
    type Send = GatedSend;
    type SendRef = <<Bot as Requester>::GetUpdates as Request>::SendRef;

    fn send(self) -> Self::Send {
        GatedSend { inner: Box::pin(self.inner.send()), gate: self.gate, taken: false }
    }

    fn send_ref(&self) -> Self::SendRef {
        self.inner.send_ref()
    }
}

#[allow(unused_imports)]
use teloxide::{errors::AsResponseParameters, payloads::*, requests::Request, types::*};
#[allow(unused_imports)]
use url::Url;
impl Requester for GatedBot {
    type Err = RequestError;
    type GetUpdates = GatedGetUpdates;
    type SetWebhook = <Bot as Requester>::SetWebhook;
    type DeleteWebhook = <Bot as Requester>::DeleteWebhook;
    type GetWebhookInfo = <Bot as Requester>::GetWebhookInfo;
    type GetMe = <Bot as Requester>::GetMe;
    type LogOut = <Bot as Requester>::LogOut;
    type Close = <Bot as Requester>::Close;
    type SendMessage = <Bot as Requester>::SendMessage;
    type ForwardMessage = <Bot as Requester>::ForwardMessage;
    type ForwardMessages = <Bot as Requester>::ForwardMessages;
    type CopyMessage = <Bot as Requester>::CopyMessage;
    type CopyMessages = <Bot as Requester>::CopyMessages;
    type SendPhoto = <Bot as Requester>::SendPhoto;
    type SendLivePhoto = <Bot as Requester>::SendLivePhoto;
    type SendAudio = <Bot as Requester>::SendAudio;
    type SendDocument = <Bot as Requester>::SendDocument;
    type SendVideo = <Bot as Requester>::SendVideo;
    type SendAnimation = <Bot as Requester>::SendAnimation;
    type SendVoice = <Bot as Requester>::SendVoice;
    type SendVideoNote = <Bot as Requester>::SendVideoNote;
    type SendWidget = <Bot as Requester>::SendWidget;
    type SendSharedWidget = <Bot as Requester>::SendSharedWidget;
    type SendPaidMedia = <Bot as Requester>::SendPaidMedia;
    type SendMediaGroup = <Bot as Requester>::SendMediaGroup;
    type SendLocation = <Bot as Requester>::SendLocation;
    type SendVenue = <Bot as Requester>::SendVenue;
    type SendContact = <Bot as Requester>::SendContact;
    type SendPoll = <Bot as Requester>::SendPoll;
    type SendChecklist = <Bot as Requester>::SendChecklist;
    type SendDice = <Bot as Requester>::SendDice;
    type SendMessageDraft = <Bot as Requester>::SendMessageDraft;
    type SendChatAction = <Bot as Requester>::SendChatAction;
    type SetMessageReaction = <Bot as Requester>::SetMessageReaction;
    type GetUserProfilePhotos = <Bot as Requester>::GetUserProfilePhotos;
    type GetUserProfileAudios = <Bot as Requester>::GetUserProfileAudios;
    type SetUserEmojiStatus = <Bot as Requester>::SetUserEmojiStatus;
    type GetFile = <Bot as Requester>::GetFile;
    type BanChatMember = <Bot as Requester>::BanChatMember;
    type UnbanChatMember = <Bot as Requester>::UnbanChatMember;
    type RestrictChatMember = <Bot as Requester>::RestrictChatMember;
    type PromoteChatMember = <Bot as Requester>::PromoteChatMember;
    type SetChatAdministratorCustomTitle = <Bot as Requester>::SetChatAdministratorCustomTitle;
    type SetChatMemberTag = <Bot as Requester>::SetChatMemberTag;
    type BanChatSenderChat = <Bot as Requester>::BanChatSenderChat;
    type UnbanChatSenderChat = <Bot as Requester>::UnbanChatSenderChat;
    type SetChatPermissions = <Bot as Requester>::SetChatPermissions;
    type ExportChatInviteLink = <Bot as Requester>::ExportChatInviteLink;
    type CreateChatInviteLink = <Bot as Requester>::CreateChatInviteLink;
    type EditChatInviteLink = <Bot as Requester>::EditChatInviteLink;
    type CreateChatSubscriptionInviteLink = <Bot as Requester>::CreateChatSubscriptionInviteLink;
    type EditChatSubscriptionInviteLink = <Bot as Requester>::EditChatSubscriptionInviteLink;
    type RevokeChatInviteLink = <Bot as Requester>::RevokeChatInviteLink;
    type ApproveChatJoinRequest = <Bot as Requester>::ApproveChatJoinRequest;
    type DeclineChatJoinRequest = <Bot as Requester>::DeclineChatJoinRequest;
    type AnswerChatJoinRequestQuery = <Bot as Requester>::AnswerChatJoinRequestQuery;
    type SendChatJoinRequestWebApp = <Bot as Requester>::SendChatJoinRequestWebApp;
    type SetChatPhoto = <Bot as Requester>::SetChatPhoto;
    type DeleteChatPhoto = <Bot as Requester>::DeleteChatPhoto;
    type SetChatTitle = <Bot as Requester>::SetChatTitle;
    type SetChatDescription = <Bot as Requester>::SetChatDescription;
    type PinChatMessage = <Bot as Requester>::PinChatMessage;
    type UnpinChatMessage = <Bot as Requester>::UnpinChatMessage;
    type UnpinAllChatMessages = <Bot as Requester>::UnpinAllChatMessages;
    type LeaveChat = <Bot as Requester>::LeaveChat;
    type GetChat = <Bot as Requester>::GetChat;
    type GetChatAdministrators = <Bot as Requester>::GetChatAdministrators;
    type GetChatMemberCount = <Bot as Requester>::GetChatMemberCount;
    type GetChatMember = <Bot as Requester>::GetChatMember;
    type GetChatShareThemeBackdrops = <Bot as Requester>::GetChatShareThemeBackdrops;
    type GetUserPersonalChatMessages = <Bot as Requester>::GetUserPersonalChatMessages;
    type SetChatStickerSet = <Bot as Requester>::SetChatStickerSet;
    type DeleteChatStickerSet = <Bot as Requester>::DeleteChatStickerSet;
    type GetForumTopicIconStickers = <Bot as Requester>::GetForumTopicIconStickers;
    type CreateForumTopic = <Bot as Requester>::CreateForumTopic;
    type EditForumTopic = <Bot as Requester>::EditForumTopic;
    type CloseForumTopic = <Bot as Requester>::CloseForumTopic;
    type ReopenForumTopic = <Bot as Requester>::ReopenForumTopic;
    type DeleteForumTopic = <Bot as Requester>::DeleteForumTopic;
    type UnpinAllForumTopicMessages = <Bot as Requester>::UnpinAllForumTopicMessages;
    type EditGeneralForumTopic = <Bot as Requester>::EditGeneralForumTopic;
    type CloseGeneralForumTopic = <Bot as Requester>::CloseGeneralForumTopic;
    type ReopenGeneralForumTopic = <Bot as Requester>::ReopenGeneralForumTopic;
    type HideGeneralForumTopic = <Bot as Requester>::HideGeneralForumTopic;
    type UnhideGeneralForumTopic = <Bot as Requester>::UnhideGeneralForumTopic;
    type UnpinAllGeneralForumTopicMessages = <Bot as Requester>::UnpinAllGeneralForumTopicMessages;
    type AnswerCallbackQuery = <Bot as Requester>::AnswerCallbackQuery;
    type AnswerWidgetQuery = <Bot as Requester>::AnswerWidgetQuery;
    type AnswerGuestQuery = <Bot as Requester>::AnswerGuestQuery;
    type GetUserChatBoosts = <Bot as Requester>::GetUserChatBoosts;
    type GetBusinessConnection = <Bot as Requester>::GetBusinessConnection;
    type GetManagedBotToken = <Bot as Requester>::GetManagedBotToken;
    type ReplaceManagedBotToken = <Bot as Requester>::ReplaceManagedBotToken;
    type GetManagedBotAccessSettings = <Bot as Requester>::GetManagedBotAccessSettings;
    type SetManagedBotAccessSettings = <Bot as Requester>::SetManagedBotAccessSettings;
    type SetMySettings = <Bot as Requester>::SetMySettings;
    type SetMyCommands = <Bot as Requester>::SetMyCommands;
    type DeleteMyCommands = <Bot as Requester>::DeleteMyCommands;
    type GetMyCommands = <Bot as Requester>::GetMyCommands;
    type SetMyName = <Bot as Requester>::SetMyName;
    type GetMyName = <Bot as Requester>::GetMyName;
    type SetMyDescription = <Bot as Requester>::SetMyDescription;
    type GetMyDescription = <Bot as Requester>::GetMyDescription;
    type SetMyShortDescription = <Bot as Requester>::SetMyShortDescription;
    type GetMyShortDescription = <Bot as Requester>::GetMyShortDescription;
    type SetMyProfilePhoto = <Bot as Requester>::SetMyProfilePhoto;
    type RemoveMyProfilePhoto = <Bot as Requester>::RemoveMyProfilePhoto;
    type SetChatMenuButton = <Bot as Requester>::SetChatMenuButton;
    type GetChatMenuButton = <Bot as Requester>::GetChatMenuButton;
    type SetMyDefaultAdministratorRights = <Bot as Requester>::SetMyDefaultAdministratorRights;
    type GetMyDefaultAdministratorRights = <Bot as Requester>::GetMyDefaultAdministratorRights;
    type GetAvailableGifts = <Bot as Requester>::GetAvailableGifts;
    type SendGift = <Bot as Requester>::SendGift;
    type GiftPremiumSubscription = <Bot as Requester>::GiftPremiumSubscription;
    type VerifyUser = <Bot as Requester>::VerifyUser;
    type VerifyChat = <Bot as Requester>::VerifyChat;
    type RemoveUserVerification = <Bot as Requester>::RemoveUserVerification;
    type RemoveChatVerification = <Bot as Requester>::RemoveChatVerification;
    type ReadBusinessMessage = <Bot as Requester>::ReadBusinessMessage;
    type DeleteBusinessMessages = <Bot as Requester>::DeleteBusinessMessages;
    type SetBusinessAccountName = <Bot as Requester>::SetBusinessAccountName;
    type SetBusinessAccountUsername = <Bot as Requester>::SetBusinessAccountUsername;
    type SetBusinessAccountBio = <Bot as Requester>::SetBusinessAccountBio;
    type SetBusinessAccountProfilePhoto = <Bot as Requester>::SetBusinessAccountProfilePhoto;
    type RemoveBusinessAccountProfilePhoto = <Bot as Requester>::RemoveBusinessAccountProfilePhoto;
    type SetBusinessAccountGiftSettings = <Bot as Requester>::SetBusinessAccountGiftSettings;
    type GetBusinessAccountStarBalance = <Bot as Requester>::GetBusinessAccountStarBalance;
    type TransferBusinessAccountStars = <Bot as Requester>::TransferBusinessAccountStars;
    type GetBusinessAccountGifts = <Bot as Requester>::GetBusinessAccountGifts;
    type GetUserGifts = <Bot as Requester>::GetUserGifts;
    type GetChatGifts = <Bot as Requester>::GetChatGifts;
    type GetUniqueGift = <Bot as Requester>::GetUniqueGift;
    type ConvertGiftToStars = <Bot as Requester>::ConvertGiftToStars;
    type UpgradeGift = <Bot as Requester>::UpgradeGift;
    type TransferGift = <Bot as Requester>::TransferGift;
    type DeleteBusinessAccountGift = <Bot as Requester>::DeleteBusinessAccountGift;
    type PostStory = <Bot as Requester>::PostStory;
    type RepostStory = <Bot as Requester>::RepostStory;
    type EditStory = <Bot as Requester>::EditStory;
    type DeleteStory = <Bot as Requester>::DeleteStory;
    type AnswerWebAppQuery = <Bot as Requester>::AnswerWebAppQuery;
    type SavePreparedInlineMessage = <Bot as Requester>::SavePreparedInlineMessage;
    type SavePreparedKeyboardButton = <Bot as Requester>::SavePreparedKeyboardButton;
    type EditMessageText = <Bot as Requester>::EditMessageText;
    type EditMessageCaption = <Bot as Requester>::EditMessageCaption;
    type EditMessageMedia = <Bot as Requester>::EditMessageMedia;
    type EditMessageLiveLocation = <Bot as Requester>::EditMessageLiveLocation;
    type StopMessageLiveLocation = <Bot as Requester>::StopMessageLiveLocation;
    type EditMessageChecklist = <Bot as Requester>::EditMessageChecklist;
    type EditMessageWidgetData = <Bot as Requester>::EditMessageWidgetData;
    type EditSharedWidgetData = <Bot as Requester>::EditSharedWidgetData;
    type EditMessageReplyMarkup = <Bot as Requester>::EditMessageReplyMarkup;
    type StopPoll = <Bot as Requester>::StopPoll;
    type EditEphemeralMessageText = <Bot as Requester>::EditEphemeralMessageText;
    type EditEphemeralMessageMedia = <Bot as Requester>::EditEphemeralMessageMedia;
    type EditEphemeralMessageCaption = <Bot as Requester>::EditEphemeralMessageCaption;
    type EditEphemeralMessageReplyMarkup = <Bot as Requester>::EditEphemeralMessageReplyMarkup;
    type ApproveSuggestedPost = <Bot as Requester>::ApproveSuggestedPost;
    type DeclineSuggestedPost = <Bot as Requester>::DeclineSuggestedPost;
    type DeleteMessage = <Bot as Requester>::DeleteMessage;
    type DeleteMessages = <Bot as Requester>::DeleteMessages;
    type DeleteEphemeralMessage = <Bot as Requester>::DeleteEphemeralMessage;
    type DeleteMessageReaction = <Bot as Requester>::DeleteMessageReaction;
    type DeleteAllMessageReactions = <Bot as Requester>::DeleteAllMessageReactions;
    type SendSticker = <Bot as Requester>::SendSticker;
    type GetStickerSet = <Bot as Requester>::GetStickerSet;
    type GetCustomEmojiStickers = <Bot as Requester>::GetCustomEmojiStickers;
    type UploadStickerFile = <Bot as Requester>::UploadStickerFile;
    type CreateNewStickerSet = <Bot as Requester>::CreateNewStickerSet;
    type AddStickerToSet = <Bot as Requester>::AddStickerToSet;
    type SetStickerPositionInSet = <Bot as Requester>::SetStickerPositionInSet;
    type DeleteStickerFromSet = <Bot as Requester>::DeleteStickerFromSet;
    type ReplaceStickerInSet = <Bot as Requester>::ReplaceStickerInSet;
    type SetStickerEmojiList = <Bot as Requester>::SetStickerEmojiList;
    type SetStickerKeywords = <Bot as Requester>::SetStickerKeywords;
    type SetStickerMaskPosition = <Bot as Requester>::SetStickerMaskPosition;
    type SetStickerSetTitle = <Bot as Requester>::SetStickerSetTitle;
    type SetStickerSetThumbnail = <Bot as Requester>::SetStickerSetThumbnail;
    type SetCustomEmojiStickerSetThumbnail = <Bot as Requester>::SetCustomEmojiStickerSetThumbnail;
    type DeleteStickerSet = <Bot as Requester>::DeleteStickerSet;
    type SendRichMessage = <Bot as Requester>::SendRichMessage;
    type SendRichMessageDraft = <Bot as Requester>::SendRichMessageDraft;
    type AnswerInlineQuery = <Bot as Requester>::AnswerInlineQuery;
    type SendInvoice = <Bot as Requester>::SendInvoice;
    type CreateInvoiceLink = <Bot as Requester>::CreateInvoiceLink;
    type AnswerShippingQuery = <Bot as Requester>::AnswerShippingQuery;
    type AnswerPreCheckoutQuery = <Bot as Requester>::AnswerPreCheckoutQuery;
    type GetMyStarBalance = <Bot as Requester>::GetMyStarBalance;
    type GetStarTransactions = <Bot as Requester>::GetStarTransactions;
    type RefundStarPayment = <Bot as Requester>::RefundStarPayment;
    type EditUserStarSubscription = <Bot as Requester>::EditUserStarSubscription;
    type SetPassportDataErrors = <Bot as Requester>::SetPassportDataErrors;
    type SendGame = <Bot as Requester>::SendGame;
    type SetGameScore = <Bot as Requester>::SetGameScore;
    type GetGameHighScores = <Bot as Requester>::GetGameHighScores;
    type EditMessageCaptionInline = <Bot as Requester>::EditMessageCaptionInline;
    type EditMessageLiveLocationInline = <Bot as Requester>::EditMessageLiveLocationInline;
    type EditMessageMediaInline = <Bot as Requester>::EditMessageMediaInline;
    type EditMessageReplyMarkupInline = <Bot as Requester>::EditMessageReplyMarkupInline;
    type EditMessageTextInline = <Bot as Requester>::EditMessageTextInline;
    type EditMessageWidgetDataInline = <Bot as Requester>::EditMessageWidgetDataInline;
    type GetChatMembersCount = <Bot as Requester>::GetChatMembersCount;
    type KickChatMember = <Bot as Requester>::KickChatMember;
    type SendGiftChat = <Bot as Requester>::SendGiftChat;
    type SetGameScoreInline = <Bot as Requester>::SetGameScoreInline;
    type StopMessageLiveLocationInline = <Bot as Requester>::StopMessageLiveLocationInline;

    fn get_updates(&self) -> Self::GetUpdates {
        GatedGetUpdates { inner: self.inner.get_updates(), gate: self.gate.clone() }
    }

    fn set_webhook(&self, url: Url) -> Self::SetWebhook {
        self.inner.set_webhook(url)
    }

    fn delete_webhook(&self) -> Self::DeleteWebhook {
        self.inner.delete_webhook()
    }

    fn get_webhook_info(&self) -> Self::GetWebhookInfo {
        self.inner.get_webhook_info()
    }

    fn get_me(&self) -> Self::GetMe {
        self.inner.get_me()
    }

    fn log_out(&self) -> Self::LogOut {
        self.inner.log_out()
    }

    fn close(&self) -> Self::Close {
        self.inner.close()
    }

    fn send_message<T>(&self, text: T) -> Self::SendMessage
    where
        T: Into<String>,
    {
        self.inner.send_message(text)
    }

    fn forward_message<C, F>(
        &self,
        chat_id: C,
        from_chat_id: F,
        message_id: MessageId,
    ) -> Self::ForwardMessage
    where
        C: Into<Recipient>,
        F: Into<Recipient>,
    {
        self.inner.forward_message(chat_id, from_chat_id, message_id)
    }

    fn forward_messages<C, F, M>(
        &self,
        chat_id: C,
        from_chat_id: F,
        message_ids: M,
    ) -> Self::ForwardMessages
    where
        C: Into<Recipient>,
        F: Into<Recipient>,
        M: IntoIterator<Item = MessageId>,
    {
        self.inner.forward_messages(chat_id, from_chat_id, message_ids)
    }

    fn copy_message<C, F>(
        &self,
        chat_id: C,
        from_chat_id: F,
        message_id: MessageId,
    ) -> Self::CopyMessage
    where
        C: Into<Recipient>,
        F: Into<Recipient>,
    {
        self.inner.copy_message(chat_id, from_chat_id, message_id)
    }

    fn copy_messages<C, F, M>(
        &self,
        chat_id: C,
        from_chat_id: F,
        message_ids: M,
    ) -> Self::CopyMessages
    where
        C: Into<Recipient>,
        F: Into<Recipient>,
        M: IntoIterator<Item = MessageId>,
    {
        self.inner.copy_messages(chat_id, from_chat_id, message_ids)
    }

    fn send_photo(&self, photo: InputFile) -> Self::SendPhoto {
        self.inner.send_photo(photo)
    }

    fn send_live_photo(&self, live_photo: InputFile, photo: InputFile) -> Self::SendLivePhoto {
        self.inner.send_live_photo(live_photo, photo)
    }

    fn send_audio(&self, audio: InputFile) -> Self::SendAudio {
        self.inner.send_audio(audio)
    }

    fn send_document(&self, document: InputFile) -> Self::SendDocument {
        self.inner.send_document(document)
    }

    fn send_video(&self, video: InputFile) -> Self::SendVideo {
        self.inner.send_video(video)
    }

    fn send_animation(&self, animation: InputFile) -> Self::SendAnimation {
        self.inner.send_animation(animation)
    }

    fn send_voice(&self, voice: InputFile) -> Self::SendVoice {
        self.inner.send_voice(voice)
    }

    fn send_video_note(&self, video_note: InputFile) -> Self::SendVideoNote {
        self.inner.send_video_note(video_note)
    }

    fn send_widget<C, H>(&self, chat_id: C, html: H) -> Self::SendWidget
    where
        C: Into<Recipient>,
        H: Into<String>,
    {
        self.inner.send_widget(chat_id, html)
    }

    fn send_shared_widget<C, W>(&self, chat_id: C, widget_id: W) -> Self::SendSharedWidget
    where
        C: Into<Recipient>,
        W: Into<String>,
    {
        self.inner.send_shared_widget(chat_id, widget_id)
    }

    fn send_paid_media<C, M>(&self, chat_id: C, star_count: u32, media: M) -> Self::SendPaidMedia
    where
        C: Into<Recipient>,
        M: IntoIterator<Item = InputPaidMedia>,
    {
        self.inner.send_paid_media(chat_id, star_count, media)
    }

    fn send_media_group<C, M>(&self, chat_id: C, media: M) -> Self::SendMediaGroup
    where
        C: Into<Recipient>,
        M: IntoIterator<Item = InputMedia>,
    {
        self.inner.send_media_group(chat_id, media)
    }

    fn send_location(&self, latitude: f64, longitude: f64) -> Self::SendLocation {
        self.inner.send_location(latitude, longitude)
    }

    fn send_venue<T, A>(
        &self,
        latitude: f64,
        longitude: f64,
        title: T,
        address: A,
    ) -> Self::SendVenue
    where
        T: Into<String>,
        A: Into<String>,
    {
        self.inner.send_venue(latitude, longitude, title, address)
    }

    fn send_contact<P, F>(&self, phone_number: P, first_name: F) -> Self::SendContact
    where
        P: Into<String>,
        F: Into<String>,
    {
        self.inner.send_contact(phone_number, first_name)
    }

    fn send_poll<C, Q, O>(&self, chat_id: C, question: Q, options: O) -> Self::SendPoll
    where
        C: Into<Recipient>,
        Q: Into<String>,
        O: IntoIterator<Item = InputPollOption>,
    {
        self.inner.send_poll(chat_id, question, options)
    }

    fn send_checklist<C>(
        &self,
        business_connection_id: BusinessConnectionId,
        chat_id: C,
        checklist: InputChecklist,
    ) -> Self::SendChecklist
    where
        C: Into<ChatId>,
    {
        self.inner.send_checklist(business_connection_id, chat_id, checklist)
    }

    fn send_dice<C>(&self, chat_id: C) -> Self::SendDice
    where
        C: Into<Recipient>,
    {
        self.inner.send_dice(chat_id)
    }

    fn send_message_draft(&self, chat_id: UserId, draft_id: i32) -> Self::SendMessageDraft {
        self.inner.send_message_draft(chat_id, draft_id)
    }

    fn send_chat_action<C>(&self, chat_id: C, action: ChatAction) -> Self::SendChatAction
    where
        C: Into<Recipient>,
    {
        self.inner.send_chat_action(chat_id, action)
    }

    fn set_message_reaction<C>(&self, chat_id: C, message_id: MessageId) -> Self::SetMessageReaction
    where
        C: Into<Recipient>,
    {
        self.inner.set_message_reaction(chat_id, message_id)
    }

    fn get_user_profile_photos(&self, user_id: UserId) -> Self::GetUserProfilePhotos {
        self.inner.get_user_profile_photos(user_id)
    }

    fn get_user_profile_audios(&self, user_id: UserId) -> Self::GetUserProfileAudios {
        self.inner.get_user_profile_audios(user_id)
    }

    fn set_user_emoji_status(&self, user_id: UserId) -> Self::SetUserEmojiStatus {
        self.inner.set_user_emoji_status(user_id)
    }

    fn get_file(&self, file_id: FileId) -> Self::GetFile {
        self.inner.get_file(file_id)
    }

    fn ban_chat_member<C>(&self, chat_id: C, user_id: UserId) -> Self::BanChatMember
    where
        C: Into<Recipient>,
    {
        self.inner.ban_chat_member(chat_id, user_id)
    }

    fn unban_chat_member<C>(&self, chat_id: C, user_id: UserId) -> Self::UnbanChatMember
    where
        C: Into<Recipient>,
    {
        self.inner.unban_chat_member(chat_id, user_id)
    }

    fn restrict_chat_member<C>(
        &self,
        chat_id: C,
        user_id: UserId,
        permissions: ChatPermissions,
    ) -> Self::RestrictChatMember
    where
        C: Into<Recipient>,
    {
        self.inner.restrict_chat_member(chat_id, user_id, permissions)
    }

    fn promote_chat_member<C>(&self, chat_id: C, user_id: UserId) -> Self::PromoteChatMember
    where
        C: Into<Recipient>,
    {
        self.inner.promote_chat_member(chat_id, user_id)
    }

    fn set_chat_administrator_custom_title<Ch, C>(
        &self,
        chat_id: Ch,
        user_id: UserId,
        custom_title: C,
    ) -> Self::SetChatAdministratorCustomTitle
    where
        Ch: Into<Recipient>,
        C: Into<String>,
    {
        self.inner.set_chat_administrator_custom_title(chat_id, user_id, custom_title)
    }

    fn set_chat_member_tag<C>(&self, chat_id: C, user_id: UserId) -> Self::SetChatMemberTag
    where
        C: Into<Recipient>,
    {
        self.inner.set_chat_member_tag(chat_id, user_id)
    }

    fn ban_chat_sender_chat<C, S>(&self, chat_id: C, sender_chat_id: S) -> Self::BanChatSenderChat
    where
        C: Into<Recipient>,
        S: Into<ChatId>,
    {
        self.inner.ban_chat_sender_chat(chat_id, sender_chat_id)
    }

    fn unban_chat_sender_chat<C, S>(
        &self,
        chat_id: C,
        sender_chat_id: S,
    ) -> Self::UnbanChatSenderChat
    where
        C: Into<Recipient>,
        S: Into<ChatId>,
    {
        self.inner.unban_chat_sender_chat(chat_id, sender_chat_id)
    }

    fn set_chat_permissions<C>(
        &self,
        chat_id: C,
        permissions: ChatPermissions,
    ) -> Self::SetChatPermissions
    where
        C: Into<Recipient>,
    {
        self.inner.set_chat_permissions(chat_id, permissions)
    }

    fn export_chat_invite_link<C>(&self, chat_id: C) -> Self::ExportChatInviteLink
    where
        C: Into<Recipient>,
    {
        self.inner.export_chat_invite_link(chat_id)
    }

    fn create_chat_invite_link<C>(&self, chat_id: C) -> Self::CreateChatInviteLink
    where
        C: Into<Recipient>,
    {
        self.inner.create_chat_invite_link(chat_id)
    }

    fn edit_chat_invite_link<C, I>(&self, chat_id: C, invite_link: I) -> Self::EditChatInviteLink
    where
        C: Into<Recipient>,
        I: Into<String>,
    {
        self.inner.edit_chat_invite_link(chat_id, invite_link)
    }

    fn create_chat_subscription_invite_link<C>(
        &self,
        chat_id: C,
        subscription_period: Seconds,
        subscription_price: u32,
    ) -> Self::CreateChatSubscriptionInviteLink
    where
        C: Into<Recipient>,
    {
        self.inner.create_chat_subscription_invite_link(
            chat_id,
            subscription_period,
            subscription_price,
        )
    }

    fn edit_chat_subscription_invite_link<C, I>(
        &self,
        chat_id: C,
        invite_link: I,
    ) -> Self::EditChatSubscriptionInviteLink
    where
        C: Into<Recipient>,
        I: Into<String>,
    {
        self.inner.edit_chat_subscription_invite_link(chat_id, invite_link)
    }

    fn revoke_chat_invite_link<C, I>(
        &self,
        chat_id: C,
        invite_link: I,
    ) -> Self::RevokeChatInviteLink
    where
        C: Into<Recipient>,
        I: Into<String>,
    {
        self.inner.revoke_chat_invite_link(chat_id, invite_link)
    }

    fn approve_chat_join_request<C>(
        &self,
        chat_id: C,
        user_id: UserId,
    ) -> Self::ApproveChatJoinRequest
    where
        C: Into<Recipient>,
    {
        self.inner.approve_chat_join_request(chat_id, user_id)
    }

    fn decline_chat_join_request<C>(
        &self,
        chat_id: C,
        user_id: UserId,
    ) -> Self::DeclineChatJoinRequest
    where
        C: Into<Recipient>,
    {
        self.inner.decline_chat_join_request(chat_id, user_id)
    }

    fn answer_chat_join_request_query<C>(
        &self,
        chat_join_request_query_id: C,
        result: ChatJoinRequestQueryResult,
    ) -> Self::AnswerChatJoinRequestQuery
    where
        C: Into<String>,
    {
        self.inner.answer_chat_join_request_query(chat_join_request_query_id, result)
    }

    fn send_chat_join_request_web_app<C>(
        &self,
        chat_join_request_query_id: C,
        web_app_url: Url,
    ) -> Self::SendChatJoinRequestWebApp
    where
        C: Into<String>,
    {
        self.inner.send_chat_join_request_web_app(chat_join_request_query_id, web_app_url)
    }

    fn set_chat_photo<C>(&self, chat_id: C, photo: InputFile) -> Self::SetChatPhoto
    where
        C: Into<Recipient>,
    {
        self.inner.set_chat_photo(chat_id, photo)
    }

    fn delete_chat_photo<C>(&self, chat_id: C) -> Self::DeleteChatPhoto
    where
        C: Into<Recipient>,
    {
        self.inner.delete_chat_photo(chat_id)
    }

    fn set_chat_title<C, T>(&self, chat_id: C, title: T) -> Self::SetChatTitle
    where
        C: Into<Recipient>,
        T: Into<String>,
    {
        self.inner.set_chat_title(chat_id, title)
    }

    fn set_chat_description<C>(&self, chat_id: C) -> Self::SetChatDescription
    where
        C: Into<Recipient>,
    {
        self.inner.set_chat_description(chat_id)
    }

    fn pin_chat_message<C>(&self, chat_id: C, message_id: MessageId) -> Self::PinChatMessage
    where
        C: Into<Recipient>,
    {
        self.inner.pin_chat_message(chat_id, message_id)
    }

    fn unpin_chat_message<C>(&self, chat_id: C) -> Self::UnpinChatMessage
    where
        C: Into<Recipient>,
    {
        self.inner.unpin_chat_message(chat_id)
    }

    fn unpin_all_chat_messages<C>(&self, chat_id: C) -> Self::UnpinAllChatMessages
    where
        C: Into<Recipient>,
    {
        self.inner.unpin_all_chat_messages(chat_id)
    }

    fn leave_chat<C>(&self, chat_id: C) -> Self::LeaveChat
    where
        C: Into<Recipient>,
    {
        self.inner.leave_chat(chat_id)
    }

    fn get_chat<C>(&self, chat_id: C) -> Self::GetChat
    where
        C: Into<Recipient>,
    {
        self.inner.get_chat(chat_id)
    }

    fn get_chat_administrators<C>(&self, chat_id: C) -> Self::GetChatAdministrators
    where
        C: Into<Recipient>,
    {
        self.inner.get_chat_administrators(chat_id)
    }

    fn get_chat_member_count<C>(&self, chat_id: C) -> Self::GetChatMemberCount
    where
        C: Into<Recipient>,
    {
        self.inner.get_chat_member_count(chat_id)
    }

    fn get_chat_member<C>(&self, chat_id: C, user_id: UserId) -> Self::GetChatMember
    where
        C: Into<Recipient>,
    {
        self.inner.get_chat_member(chat_id, user_id)
    }

    fn get_chat_share_theme_backdrops(&self) -> Self::GetChatShareThemeBackdrops {
        self.inner.get_chat_share_theme_backdrops()
    }

    fn get_user_personal_chat_messages(
        &self,
        user_id: UserId,
        limit: u8,
    ) -> Self::GetUserPersonalChatMessages {
        self.inner.get_user_personal_chat_messages(user_id, limit)
    }

    fn set_chat_sticker_set<C, S>(&self, chat_id: C, sticker_set_name: S) -> Self::SetChatStickerSet
    where
        C: Into<Recipient>,
        S: Into<String>,
    {
        self.inner.set_chat_sticker_set(chat_id, sticker_set_name)
    }

    fn delete_chat_sticker_set<C>(&self, chat_id: C) -> Self::DeleteChatStickerSet
    where
        C: Into<Recipient>,
    {
        self.inner.delete_chat_sticker_set(chat_id)
    }

    fn get_forum_topic_icon_stickers(&self) -> Self::GetForumTopicIconStickers {
        self.inner.get_forum_topic_icon_stickers()
    }

    fn create_forum_topic<C, N>(&self, chat_id: C, name: N) -> Self::CreateForumTopic
    where
        C: Into<Recipient>,
        N: Into<String>,
    {
        self.inner.create_forum_topic(chat_id, name)
    }

    fn edit_forum_topic<C>(&self, chat_id: C, message_thread_id: ThreadId) -> Self::EditForumTopic
    where
        C: Into<Recipient>,
    {
        self.inner.edit_forum_topic(chat_id, message_thread_id)
    }

    fn close_forum_topic<C>(&self, chat_id: C, message_thread_id: ThreadId) -> Self::CloseForumTopic
    where
        C: Into<Recipient>,
    {
        self.inner.close_forum_topic(chat_id, message_thread_id)
    }

    fn reopen_forum_topic<C>(
        &self,
        chat_id: C,
        message_thread_id: ThreadId,
    ) -> Self::ReopenForumTopic
    where
        C: Into<Recipient>,
    {
        self.inner.reopen_forum_topic(chat_id, message_thread_id)
    }

    fn delete_forum_topic<C>(
        &self,
        chat_id: C,
        message_thread_id: ThreadId,
    ) -> Self::DeleteForumTopic
    where
        C: Into<Recipient>,
    {
        self.inner.delete_forum_topic(chat_id, message_thread_id)
    }

    fn unpin_all_forum_topic_messages<C>(
        &self,
        chat_id: C,
        message_thread_id: ThreadId,
    ) -> Self::UnpinAllForumTopicMessages
    where
        C: Into<Recipient>,
    {
        self.inner.unpin_all_forum_topic_messages(chat_id, message_thread_id)
    }

    fn edit_general_forum_topic<C, N>(&self, chat_id: C, name: N) -> Self::EditGeneralForumTopic
    where
        C: Into<Recipient>,
        N: Into<String>,
    {
        self.inner.edit_general_forum_topic(chat_id, name)
    }

    fn close_general_forum_topic<C>(&self, chat_id: C) -> Self::CloseGeneralForumTopic
    where
        C: Into<Recipient>,
    {
        self.inner.close_general_forum_topic(chat_id)
    }

    fn reopen_general_forum_topic<C>(&self, chat_id: C) -> Self::ReopenGeneralForumTopic
    where
        C: Into<Recipient>,
    {
        self.inner.reopen_general_forum_topic(chat_id)
    }

    fn hide_general_forum_topic<C>(&self, chat_id: C) -> Self::HideGeneralForumTopic
    where
        C: Into<Recipient>,
    {
        self.inner.hide_general_forum_topic(chat_id)
    }

    fn unhide_general_forum_topic<C>(&self, chat_id: C) -> Self::UnhideGeneralForumTopic
    where
        C: Into<Recipient>,
    {
        self.inner.unhide_general_forum_topic(chat_id)
    }

    fn unpin_all_general_forum_topic_messages<C>(
        &self,
        chat_id: C,
    ) -> Self::UnpinAllGeneralForumTopicMessages
    where
        C: Into<Recipient>,
    {
        self.inner.unpin_all_general_forum_topic_messages(chat_id)
    }

    fn answer_callback_query(
        &self,
        callback_query_id: CallbackQueryId,
    ) -> Self::AnswerCallbackQuery {
        self.inner.answer_callback_query(callback_query_id)
    }

    fn answer_widget_query<W>(&self, widget_query_id: W) -> Self::AnswerWidgetQuery
    where
        W: Into<String>,
    {
        self.inner.answer_widget_query(widget_query_id)
    }

    fn answer_guest_query<G>(
        &self,
        guest_query_id: G,
        result: InlineQueryResult,
    ) -> Self::AnswerGuestQuery
    where
        G: Into<String>,
    {
        self.inner.answer_guest_query(guest_query_id, result)
    }

    fn get_user_chat_boosts<C>(&self, chat_id: C, user_id: UserId) -> Self::GetUserChatBoosts
    where
        C: Into<Recipient>,
    {
        self.inner.get_user_chat_boosts(chat_id, user_id)
    }

    fn get_business_connection(
        &self,
        business_connection_id: BusinessConnectionId,
    ) -> Self::GetBusinessConnection {
        self.inner.get_business_connection(business_connection_id)
    }

    fn get_managed_bot_token(&self, user_id: UserId) -> Self::GetManagedBotToken {
        self.inner.get_managed_bot_token(user_id)
    }

    fn replace_managed_bot_token(&self, user_id: UserId) -> Self::ReplaceManagedBotToken {
        self.inner.replace_managed_bot_token(user_id)
    }

    fn get_managed_bot_access_settings(
        &self,
        user_id: UserId,
    ) -> Self::GetManagedBotAccessSettings {
        self.inner.get_managed_bot_access_settings(user_id)
    }

    fn set_managed_bot_access_settings(
        &self,
        user_id: UserId,
        is_access_restricted: bool,
    ) -> Self::SetManagedBotAccessSettings {
        self.inner.set_managed_bot_access_settings(user_id, is_access_restricted)
    }

    fn set_my_settings(&self) -> Self::SetMySettings {
        self.inner.set_my_settings()
    }

    fn set_my_commands<C>(&self, commands: C) -> Self::SetMyCommands
    where
        C: IntoIterator<Item = BotCommand>,
    {
        self.inner.set_my_commands(commands)
    }

    fn delete_my_commands(&self) -> Self::DeleteMyCommands {
        self.inner.delete_my_commands()
    }

    fn get_my_commands(&self) -> Self::GetMyCommands {
        self.inner.get_my_commands()
    }

    fn set_my_name(&self) -> Self::SetMyName {
        self.inner.set_my_name()
    }

    fn get_my_name(&self) -> Self::GetMyName {
        self.inner.get_my_name()
    }

    fn set_my_description(&self) -> Self::SetMyDescription {
        self.inner.set_my_description()
    }

    fn get_my_description(&self) -> Self::GetMyDescription {
        self.inner.get_my_description()
    }

    fn set_my_short_description(&self) -> Self::SetMyShortDescription {
        self.inner.set_my_short_description()
    }

    fn get_my_short_description(&self) -> Self::GetMyShortDescription {
        self.inner.get_my_short_description()
    }

    fn set_my_profile_photo(&self, photo: InputProfilePhoto) -> Self::SetMyProfilePhoto {
        self.inner.set_my_profile_photo(photo)
    }

    fn remove_my_profile_photo(&self) -> Self::RemoveMyProfilePhoto {
        self.inner.remove_my_profile_photo()
    }

    fn set_chat_menu_button(&self) -> Self::SetChatMenuButton {
        self.inner.set_chat_menu_button()
    }

    fn get_chat_menu_button(&self) -> Self::GetChatMenuButton {
        self.inner.get_chat_menu_button()
    }

    fn set_my_default_administrator_rights(&self) -> Self::SetMyDefaultAdministratorRights {
        self.inner.set_my_default_administrator_rights()
    }

    fn get_my_default_administrator_rights(&self) -> Self::GetMyDefaultAdministratorRights {
        self.inner.get_my_default_administrator_rights()
    }

    fn get_available_gifts(&self) -> Self::GetAvailableGifts {
        self.inner.get_available_gifts()
    }

    fn send_gift(&self, user_id: UserId, gift_id: GiftId) -> Self::SendGift {
        self.inner.send_gift(user_id, gift_id)
    }

    fn gift_premium_subscription(
        &self,
        user_id: UserId,
        month_count: u8,
        star_count: u32,
    ) -> Self::GiftPremiumSubscription {
        self.inner.gift_premium_subscription(user_id, month_count, star_count)
    }

    fn verify_user(&self, user_id: UserId) -> Self::VerifyUser {
        self.inner.verify_user(user_id)
    }

    fn verify_chat<C>(&self, chat_id: C) -> Self::VerifyChat
    where
        C: Into<Recipient>,
    {
        self.inner.verify_chat(chat_id)
    }

    fn remove_user_verification(&self, user_id: UserId) -> Self::RemoveUserVerification {
        self.inner.remove_user_verification(user_id)
    }

    fn remove_chat_verification<C>(&self, chat_id: C) -> Self::RemoveChatVerification
    where
        C: Into<Recipient>,
    {
        self.inner.remove_chat_verification(chat_id)
    }

    fn read_business_message<C>(
        &self,
        business_connection_id: BusinessConnectionId,
        chat_id: C,
        message_id: MessageId,
    ) -> Self::ReadBusinessMessage
    where
        C: Into<ChatId>,
    {
        self.inner.read_business_message(business_connection_id, chat_id, message_id)
    }

    fn delete_business_messages<M>(
        &self,
        business_connection_id: BusinessConnectionId,
        message_ids: M,
    ) -> Self::DeleteBusinessMessages
    where
        M: IntoIterator<Item = MessageId>,
    {
        self.inner.delete_business_messages(business_connection_id, message_ids)
    }

    fn set_business_account_name<F>(
        &self,
        business_connection_id: BusinessConnectionId,
        first_name: F,
    ) -> Self::SetBusinessAccountName
    where
        F: Into<String>,
    {
        self.inner.set_business_account_name(business_connection_id, first_name)
    }

    fn set_business_account_username(
        &self,
        business_connection_id: BusinessConnectionId,
    ) -> Self::SetBusinessAccountUsername {
        self.inner.set_business_account_username(business_connection_id)
    }

    fn set_business_account_bio(
        &self,
        business_connection_id: BusinessConnectionId,
    ) -> Self::SetBusinessAccountBio {
        self.inner.set_business_account_bio(business_connection_id)
    }

    fn set_business_account_profile_photo(
        &self,
        business_connection_id: BusinessConnectionId,
        photo: InputProfilePhoto,
    ) -> Self::SetBusinessAccountProfilePhoto {
        self.inner.set_business_account_profile_photo(business_connection_id, photo)
    }

    fn remove_business_account_profile_photo(
        &self,
        business_connection_id: BusinessConnectionId,
    ) -> Self::RemoveBusinessAccountProfilePhoto {
        self.inner.remove_business_account_profile_photo(business_connection_id)
    }

    fn set_business_account_gift_settings(
        &self,
        business_connection_id: BusinessConnectionId,
        show_gift_button: bool,
        accepted_gift_types: AcceptedGiftTypes,
    ) -> Self::SetBusinessAccountGiftSettings {
        self.inner.set_business_account_gift_settings(
            business_connection_id,
            show_gift_button,
            accepted_gift_types,
        )
    }

    fn get_business_account_star_balance(
        &self,
        business_connection_id: BusinessConnectionId,
    ) -> Self::GetBusinessAccountStarBalance {
        self.inner.get_business_account_star_balance(business_connection_id)
    }

    fn transfer_business_account_stars(
        &self,
        business_connection_id: BusinessConnectionId,
        star_count: u32,
    ) -> Self::TransferBusinessAccountStars {
        self.inner.transfer_business_account_stars(business_connection_id, star_count)
    }

    fn get_business_account_gifts(
        &self,
        business_connection_id: BusinessConnectionId,
    ) -> Self::GetBusinessAccountGifts {
        self.inner.get_business_account_gifts(business_connection_id)
    }

    fn get_user_gifts(&self, user_id: UserId) -> Self::GetUserGifts {
        self.inner.get_user_gifts(user_id)
    }

    fn get_chat_gifts<C>(&self, chat_id: C) -> Self::GetChatGifts
    where
        C: Into<Recipient>,
    {
        self.inner.get_chat_gifts(chat_id)
    }

    fn get_unique_gift<N>(&self, name: N) -> Self::GetUniqueGift
    where
        N: Into<String>,
    {
        self.inner.get_unique_gift(name)
    }

    fn convert_gift_to_stars(
        &self,
        business_connection_id: BusinessConnectionId,
        owned_gift_id: OwnedGiftId,
    ) -> Self::ConvertGiftToStars {
        self.inner.convert_gift_to_stars(business_connection_id, owned_gift_id)
    }

    fn upgrade_gift(
        &self,
        business_connection_id: BusinessConnectionId,
        owned_gift_id: OwnedGiftId,
    ) -> Self::UpgradeGift {
        self.inner.upgrade_gift(business_connection_id, owned_gift_id)
    }

    fn transfer_gift<N>(
        &self,
        business_connection_id: BusinessConnectionId,
        owned_gift_id: OwnedGiftId,
        new_owner_chat_id: N,
    ) -> Self::TransferGift
    where
        N: Into<ChatId>,
    {
        self.inner.transfer_gift(business_connection_id, owned_gift_id, new_owner_chat_id)
    }

    fn delete_business_account_gift(
        &self,
        business_connection_id: BusinessConnectionId,
        owned_gift_id: OwnedGiftId,
    ) -> Self::DeleteBusinessAccountGift {
        self.inner.delete_business_account_gift(business_connection_id, owned_gift_id)
    }

    fn post_story(
        &self,
        business_connection_id: BusinessConnectionId,
        content: InputStoryContent,
        active_period: Seconds,
    ) -> Self::PostStory {
        self.inner.post_story(business_connection_id, content, active_period)
    }

    fn repost_story<F>(
        &self,
        business_connection_id: BusinessConnectionId,
        from_chat_id: F,
        from_story_id: StoryId,
        active_period: Seconds,
    ) -> Self::RepostStory
    where
        F: Into<ChatId>,
    {
        self.inner.repost_story(business_connection_id, from_chat_id, from_story_id, active_period)
    }

    fn edit_story(
        &self,
        business_connection_id: BusinessConnectionId,
        story_id: StoryId,
        content: InputStoryContent,
    ) -> Self::EditStory {
        self.inner.edit_story(business_connection_id, story_id, content)
    }

    fn delete_story(
        &self,
        business_connection_id: BusinessConnectionId,
        story_id: StoryId,
    ) -> Self::DeleteStory {
        self.inner.delete_story(business_connection_id, story_id)
    }

    fn answer_web_app_query<W>(
        &self,
        web_app_query_id: W,
        result: InlineQueryResult,
    ) -> Self::AnswerWebAppQuery
    where
        W: Into<String>,
    {
        self.inner.answer_web_app_query(web_app_query_id, result)
    }

    fn save_prepared_inline_message(
        &self,
        user_id: UserId,
        result: InlineQueryResult,
    ) -> Self::SavePreparedInlineMessage {
        self.inner.save_prepared_inline_message(user_id, result)
    }

    fn save_prepared_keyboard_button(
        &self,
        user_id: UserId,
        button: KeyboardButton,
    ) -> Self::SavePreparedKeyboardButton {
        self.inner.save_prepared_keyboard_button(user_id, button)
    }

    fn edit_message_text<C, T>(
        &self,
        chat_id: C,
        message_id: MessageId,
        text: T,
    ) -> Self::EditMessageText
    where
        C: Into<Recipient>,
        T: Into<String>,
    {
        self.inner.edit_message_text(chat_id, message_id, text)
    }

    fn edit_message_caption<C>(&self, chat_id: C, message_id: MessageId) -> Self::EditMessageCaption
    where
        C: Into<Recipient>,
    {
        self.inner.edit_message_caption(chat_id, message_id)
    }

    fn edit_message_media<C>(
        &self,
        chat_id: C,
        message_id: MessageId,
        media: InputMedia,
    ) -> Self::EditMessageMedia
    where
        C: Into<Recipient>,
    {
        self.inner.edit_message_media(chat_id, message_id, media)
    }

    fn edit_message_live_location<C>(
        &self,
        chat_id: C,
        message_id: MessageId,
        latitude: f64,
        longitude: f64,
    ) -> Self::EditMessageLiveLocation
    where
        C: Into<Recipient>,
    {
        self.inner.edit_message_live_location(chat_id, message_id, latitude, longitude)
    }

    fn stop_message_live_location<C>(
        &self,
        chat_id: C,
        message_id: MessageId,
    ) -> Self::StopMessageLiveLocation
    where
        C: Into<Recipient>,
    {
        self.inner.stop_message_live_location(chat_id, message_id)
    }

    fn edit_message_checklist<C>(
        &self,
        business_connection_id: BusinessConnectionId,
        chat_id: C,
        message_id: MessageId,
        checklist: InputChecklist,
    ) -> Self::EditMessageChecklist
    where
        C: Into<ChatId>,
    {
        self.inner.edit_message_checklist(business_connection_id, chat_id, message_id, checklist)
    }

    fn edit_message_widget_data<C>(
        &self,
        chat_id: C,
        message_id: MessageId,
    ) -> Self::EditMessageWidgetData
    where
        C: Into<Recipient>,
    {
        self.inner.edit_message_widget_data(chat_id, message_id)
    }

    fn edit_shared_widget_data<W, P>(
        &self,
        widget_id: W,
        public_data: P,
    ) -> Self::EditSharedWidgetData
    where
        W: Into<String>,
        P: Into<String>,
    {
        self.inner.edit_shared_widget_data(widget_id, public_data)
    }

    fn edit_message_reply_markup<C>(
        &self,
        chat_id: C,
        message_id: MessageId,
    ) -> Self::EditMessageReplyMarkup
    where
        C: Into<Recipient>,
    {
        self.inner.edit_message_reply_markup(chat_id, message_id)
    }

    fn stop_poll<C>(&self, chat_id: C, message_id: MessageId) -> Self::StopPoll
    where
        C: Into<Recipient>,
    {
        self.inner.stop_poll(chat_id, message_id)
    }

    fn edit_ephemeral_message_text<C>(
        &self,
        chat_id: C,
        receiver_user_id: UserId,
        ephemeral_message_id: i32,
    ) -> Self::EditEphemeralMessageText
    where
        C: Into<Recipient>,
    {
        self.inner.edit_ephemeral_message_text(chat_id, receiver_user_id, ephemeral_message_id)
    }

    fn edit_ephemeral_message_media<C>(
        &self,
        chat_id: C,
        receiver_user_id: UserId,
        ephemeral_message_id: i32,
        media: InputMedia,
    ) -> Self::EditEphemeralMessageMedia
    where
        C: Into<Recipient>,
    {
        self.inner.edit_ephemeral_message_media(
            chat_id,
            receiver_user_id,
            ephemeral_message_id,
            media,
        )
    }

    fn edit_ephemeral_message_caption<C>(
        &self,
        chat_id: C,
        receiver_user_id: UserId,
        ephemeral_message_id: i32,
    ) -> Self::EditEphemeralMessageCaption
    where
        C: Into<Recipient>,
    {
        self.inner.edit_ephemeral_message_caption(chat_id, receiver_user_id, ephemeral_message_id)
    }

    fn edit_ephemeral_message_reply_markup<C>(
        &self,
        chat_id: C,
        receiver_user_id: UserId,
        ephemeral_message_id: i32,
    ) -> Self::EditEphemeralMessageReplyMarkup
    where
        C: Into<Recipient>,
    {
        self.inner.edit_ephemeral_message_reply_markup(
            chat_id,
            receiver_user_id,
            ephemeral_message_id,
        )
    }

    fn approve_suggested_post<C>(
        &self,
        chat_id: C,
        message_id: MessageId,
    ) -> Self::ApproveSuggestedPost
    where
        C: Into<ChatId>,
    {
        self.inner.approve_suggested_post(chat_id, message_id)
    }

    fn decline_suggested_post<C>(
        &self,
        chat_id: C,
        message_id: MessageId,
    ) -> Self::DeclineSuggestedPost
    where
        C: Into<ChatId>,
    {
        self.inner.decline_suggested_post(chat_id, message_id)
    }

    fn delete_message<C>(&self, chat_id: C, message_id: MessageId) -> Self::DeleteMessage
    where
        C: Into<Recipient>,
    {
        self.inner.delete_message(chat_id, message_id)
    }

    fn delete_messages<C, M>(&self, chat_id: C, message_ids: M) -> Self::DeleteMessages
    where
        C: Into<Recipient>,
        M: IntoIterator<Item = MessageId>,
    {
        self.inner.delete_messages(chat_id, message_ids)
    }

    fn delete_ephemeral_message<C>(
        &self,
        chat_id: C,
        receiver_user_id: UserId,
        ephemeral_message_id: i32,
    ) -> Self::DeleteEphemeralMessage
    where
        C: Into<Recipient>,
    {
        self.inner.delete_ephemeral_message(chat_id, receiver_user_id, ephemeral_message_id)
    }

    fn delete_message_reaction<C>(
        &self,
        chat_id: C,
        message_id: MessageId,
    ) -> Self::DeleteMessageReaction
    where
        C: Into<Recipient>,
    {
        self.inner.delete_message_reaction(chat_id, message_id)
    }

    fn delete_all_message_reactions<C>(&self, chat_id: C) -> Self::DeleteAllMessageReactions
    where
        C: Into<Recipient>,
    {
        self.inner.delete_all_message_reactions(chat_id)
    }

    fn send_sticker(&self, sticker: InputFile) -> Self::SendSticker {
        self.inner.send_sticker(sticker)
    }

    fn get_sticker_set<N>(&self, name: N) -> Self::GetStickerSet
    where
        N: Into<String>,
    {
        self.inner.get_sticker_set(name)
    }

    fn get_custom_emoji_stickers<C>(&self, custom_emoji_ids: C) -> Self::GetCustomEmojiStickers
    where
        C: IntoIterator<Item = CustomEmojiId>,
    {
        self.inner.get_custom_emoji_stickers(custom_emoji_ids)
    }

    fn upload_sticker_file(
        &self,
        user_id: UserId,
        sticker: InputFile,
        sticker_format: StickerFormat,
    ) -> Self::UploadStickerFile {
        self.inner.upload_sticker_file(user_id, sticker, sticker_format)
    }

    fn create_new_sticker_set<N, T, S>(
        &self,
        user_id: UserId,
        name: N,
        title: T,
        stickers: S,
    ) -> Self::CreateNewStickerSet
    where
        N: Into<String>,
        T: Into<String>,
        S: IntoIterator<Item = InputSticker>,
    {
        self.inner.create_new_sticker_set(user_id, name, title, stickers)
    }

    fn add_sticker_to_set<N>(
        &self,
        user_id: UserId,
        name: N,
        sticker: InputSticker,
    ) -> Self::AddStickerToSet
    where
        N: Into<String>,
    {
        self.inner.add_sticker_to_set(user_id, name, sticker)
    }

    fn set_sticker_position_in_set<S>(
        &self,
        sticker: S,
        position: u32,
    ) -> Self::SetStickerPositionInSet
    where
        S: Into<String>,
    {
        self.inner.set_sticker_position_in_set(sticker, position)
    }

    fn delete_sticker_from_set<S>(&self, sticker: S) -> Self::DeleteStickerFromSet
    where
        S: Into<String>,
    {
        self.inner.delete_sticker_from_set(sticker)
    }

    fn replace_sticker_in_set<N, O>(
        &self,
        user_id: UserId,
        name: N,
        old_sticker: O,
        sticker: InputSticker,
    ) -> Self::ReplaceStickerInSet
    where
        N: Into<String>,
        O: Into<String>,
    {
        self.inner.replace_sticker_in_set(user_id, name, old_sticker, sticker)
    }

    fn set_sticker_emoji_list<S, E>(&self, sticker: S, emoji_list: E) -> Self::SetStickerEmojiList
    where
        S: Into<String>,
        E: IntoIterator<Item = String>,
    {
        self.inner.set_sticker_emoji_list(sticker, emoji_list)
    }

    fn set_sticker_keywords<S>(&self, sticker: S) -> Self::SetStickerKeywords
    where
        S: Into<String>,
    {
        self.inner.set_sticker_keywords(sticker)
    }

    fn set_sticker_mask_position<S>(&self, sticker: S) -> Self::SetStickerMaskPosition
    where
        S: Into<String>,
    {
        self.inner.set_sticker_mask_position(sticker)
    }

    fn set_sticker_set_title<N, T>(&self, name: N, title: T) -> Self::SetStickerSetTitle
    where
        N: Into<String>,
        T: Into<String>,
    {
        self.inner.set_sticker_set_title(name, title)
    }

    fn set_sticker_set_thumbnail<N>(
        &self,
        name: N,
        user_id: UserId,
        format: StickerFormat,
    ) -> Self::SetStickerSetThumbnail
    where
        N: Into<String>,
    {
        self.inner.set_sticker_set_thumbnail(name, user_id, format)
    }

    fn set_custom_emoji_sticker_set_thumbnail<N>(
        &self,
        name: N,
    ) -> Self::SetCustomEmojiStickerSetThumbnail
    where
        N: Into<String>,
    {
        self.inner.set_custom_emoji_sticker_set_thumbnail(name)
    }

    fn delete_sticker_set<N>(&self, name: N) -> Self::DeleteStickerSet
    where
        N: Into<String>,
    {
        self.inner.delete_sticker_set(name)
    }

    fn send_rich_message(&self, rich_message: InputRichMessage) -> Self::SendRichMessage {
        self.inner.send_rich_message(rich_message)
    }

    fn send_rich_message_draft(
        &self,
        chat_id: UserId,
        draft_id: i32,
        rich_message: InputRichMessage,
    ) -> Self::SendRichMessageDraft {
        self.inner.send_rich_message_draft(chat_id, draft_id, rich_message)
    }

    fn answer_inline_query<R>(
        &self,
        inline_query_id: InlineQueryId,
        results: R,
    ) -> Self::AnswerInlineQuery
    where
        R: IntoIterator<Item = InlineQueryResult>,
    {
        self.inner.answer_inline_query(inline_query_id, results)
    }

    fn send_invoice<Ch, T, D, Pa, C, P>(
        &self,
        chat_id: Ch,
        title: T,
        description: D,
        payload: Pa,
        currency: C,
        prices: P,
    ) -> Self::SendInvoice
    where
        Ch: Into<Recipient>,
        T: Into<String>,
        D: Into<String>,
        Pa: Into<String>,
        C: Into<String>,
        P: IntoIterator<Item = LabeledPrice>,
    {
        self.inner.send_invoice(chat_id, title, description, payload, currency, prices)
    }

    fn create_invoice_link<T, D, Pa, C, P>(
        &self,
        title: T,
        description: D,
        payload: Pa,
        currency: C,
        prices: P,
    ) -> Self::CreateInvoiceLink
    where
        T: Into<String>,
        D: Into<String>,
        Pa: Into<String>,
        C: Into<String>,
        P: IntoIterator<Item = LabeledPrice>,
    {
        self.inner.create_invoice_link(title, description, payload, currency, prices)
    }

    fn answer_shipping_query(
        &self,
        shipping_query_id: ShippingQueryId,
        ok: bool,
    ) -> Self::AnswerShippingQuery {
        self.inner.answer_shipping_query(shipping_query_id, ok)
    }

    fn answer_pre_checkout_query(
        &self,
        pre_checkout_query_id: PreCheckoutQueryId,
        ok: bool,
    ) -> Self::AnswerPreCheckoutQuery {
        self.inner.answer_pre_checkout_query(pre_checkout_query_id, ok)
    }

    fn get_my_star_balance(&self) -> Self::GetMyStarBalance {
        self.inner.get_my_star_balance()
    }

    fn get_star_transactions(&self) -> Self::GetStarTransactions {
        self.inner.get_star_transactions()
    }

    fn refund_star_payment(
        &self,
        user_id: UserId,
        telegram_payment_charge_id: TelegramTransactionId,
    ) -> Self::RefundStarPayment {
        self.inner.refund_star_payment(user_id, telegram_payment_charge_id)
    }

    fn edit_user_star_subscription(
        &self,
        user_id: UserId,
        telegram_payment_charge_id: TelegramTransactionId,
        is_canceled: bool,
    ) -> Self::EditUserStarSubscription {
        self.inner.edit_user_star_subscription(user_id, telegram_payment_charge_id, is_canceled)
    }

    fn set_passport_data_errors<E>(&self, user_id: UserId, errors: E) -> Self::SetPassportDataErrors
    where
        E: IntoIterator<Item = PassportElementError>,
    {
        self.inner.set_passport_data_errors(user_id, errors)
    }

    fn send_game<C, G>(&self, chat_id: C, game_short_name: G) -> Self::SendGame
    where
        C: Into<ChatId>,
        G: Into<String>,
    {
        self.inner.send_game(chat_id, game_short_name)
    }

    fn set_game_score(
        &self,
        user_id: UserId,
        score: u64,
        chat_id: u32,
        message_id: MessageId,
    ) -> Self::SetGameScore {
        self.inner.set_game_score(user_id, score, chat_id, message_id)
    }

    fn get_game_high_scores<T>(&self, user_id: UserId, target: T) -> Self::GetGameHighScores
    where
        T: Into<TargetMessage>,
    {
        self.inner.get_game_high_scores(user_id, target)
    }

    fn edit_message_caption_inline<I>(&self, inline_message_id: I) -> Self::EditMessageCaptionInline
    where
        I: Into<String>,
    {
        self.inner.edit_message_caption_inline(inline_message_id)
    }

    fn edit_message_live_location_inline<I>(
        &self,
        inline_message_id: I,
        latitude: f64,
        longitude: f64,
    ) -> Self::EditMessageLiveLocationInline
    where
        I: Into<String>,
    {
        self.inner.edit_message_live_location_inline(inline_message_id, latitude, longitude)
    }

    fn edit_message_media_inline<I>(
        &self,
        inline_message_id: I,
        media: InputMedia,
    ) -> Self::EditMessageMediaInline
    where
        I: Into<String>,
    {
        self.inner.edit_message_media_inline(inline_message_id, media)
    }

    fn edit_message_reply_markup_inline<I>(
        &self,
        inline_message_id: I,
    ) -> Self::EditMessageReplyMarkupInline
    where
        I: Into<String>,
    {
        self.inner.edit_message_reply_markup_inline(inline_message_id)
    }

    fn edit_message_text_inline<I, T>(
        &self,
        inline_message_id: I,
        text: T,
    ) -> Self::EditMessageTextInline
    where
        I: Into<String>,
        T: Into<String>,
    {
        self.inner.edit_message_text_inline(inline_message_id, text)
    }

    fn edit_message_widget_data_inline<I>(
        &self,
        inline_message_id: I,
    ) -> Self::EditMessageWidgetDataInline
    where
        I: Into<String>,
    {
        self.inner.edit_message_widget_data_inline(inline_message_id)
    }

    fn get_chat_members_count<C>(&self, chat_id: C) -> Self::GetChatMembersCount
    where
        C: Into<Recipient>,
    {
        self.inner.get_chat_members_count(chat_id)
    }

    fn kick_chat_member<C>(&self, chat_id: C, user_id: UserId) -> Self::KickChatMember
    where
        C: Into<Recipient>,
    {
        self.inner.kick_chat_member(chat_id, user_id)
    }

    fn send_gift_chat<C>(&self, chat_id: C, gift_id: GiftId) -> Self::SendGiftChat
    where
        C: Into<Recipient>,
    {
        self.inner.send_gift_chat(chat_id, gift_id)
    }

    fn set_game_score_inline<I>(
        &self,
        user_id: UserId,
        score: u64,
        inline_message_id: I,
    ) -> Self::SetGameScoreInline
    where
        I: Into<String>,
    {
        self.inner.set_game_score_inline(user_id, score, inline_message_id)
    }

    fn stop_message_live_location_inline<I>(
        &self,
        inline_message_id: I,
    ) -> Self::StopMessageLiveLocationInline
    where
        I: Into<String>,
    {
        self.inner.stop_message_live_location_inline(inline_message_id)
    }
}

#[tokio::test]
async fn controlled_requester_drop_after_buffering_does_not_acknowledge() {
    use std::{
        pin::Pin,
        sync::{
            atomic::{AtomicBool, Ordering},
            Arc, Mutex,
        },
        task::{Context, Poll},
    };

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let requests_seen: Arc<Mutex<usize>> = Arc::new(Mutex::new(0));
    let server_seen = requests_seen.clone();
    let exchanges = vec![
        Exchange { offset: 0, graceful: false, ids: vec![10, 11] },
        Exchange { offset: 0, graceful: false, ids: vec![10, 11] },
        Exchange { offset: 12, graceful: true, ids: vec![] },
    ];
    let server = async move {
        for (index, exchange) in exchanges.into_iter().enumerate() {
            let (socket, _) = listener.accept().await.unwrap();
            *server_seen.lock().unwrap() += 1;
            let mut socket = socket.into_std().unwrap();
            socket.set_nonblocking(false).unwrap();
            tokio::task::spawn_blocking(move || {
                socket.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
                let raw = read_http_request(&mut socket);
                let (head, body) =
                    std::str::from_utf8(&raw).unwrap().split_once("\r\n\r\n").unwrap();
                assert!(head.starts_with("POST /bot123:offline/GetUpdates "), "{head}");
                let body: Value = serde_json::from_str(body).unwrap();
                assert_eq!(body["offset"], json!(exchange.offset), "request {}", index + 1);
                if exchange.graceful {
                    assert_eq!(body.get("limit"), Some(&json!(1)), "request {}", index + 1);
                }
                let updates: Vec<Value> = exchange
                    .ids
                    .iter()
                    .map(|id| json!({"update_id": id, "future_update": {}}))
                    .collect();
                let response = json!({"ok": true, "result": updates}).to_string();
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
                     {}\r\nConnection: close\r\n\r\n{response}",
                    response.len()
                )
                .unwrap();
            })
            .await
            .unwrap();
        }
    };
    let server_handle = tokio::spawn(server);

    let outcome = tokio::time::timeout(Duration::from_secs(10), async {
        let gate =
            Arc::new(Gate { open: AtomicBool::new(false), result_taken: AtomicBool::new(false) });
        let url = format!("http://{addr}").parse().unwrap();
        let gated =
            GatedBot { inner: Bot::new("123:offline").set_api_url(url), gate: gate.clone() };
        let mut polling = Polling::builder(gated).backoff_strategy(|_| Duration::ZERO).build();

        let token = polling.stop_token();
        let mut stream = Box::pin(polling.as_stream());
        let waker = futures::task::noop_waker();
        let mut cx = Context::from_waker(&waker);

        // Closed gate: polling creates the gated future but must not
        // reach the server at all.
        for _ in 0..3 {
            match Pin::as_mut(&mut stream).poll_next(&mut cx) {
                Poll::Pending => {}
                other => panic!("unexpected poll before gate open: {other:?}"),
            }
        }
        assert_eq!(*requests_seen.lock().unwrap(), 0, "gate closed: no HTTP request yet");

        // Open the gate and poll until the buffering poll happens. The
        // gated future sets result_taken synchronously inside that
        // poll; check immediately after each poll and drop the stream
        // before any further poll could yield (single task: no race).
        gate.open.store(true, Ordering::SeqCst);
        loop {
            match Pin::as_mut(&mut stream).poll_next(&mut cx) {
                Poll::Ready(Some(Ok(upd))) => {
                    panic!("stream yielded {} before buffering was observed", upd.id.0)
                }
                Poll::Ready(Some(Err(err))) => panic!("unexpected poll error: {err:?}"),
                Poll::Ready(None) => panic!("stream ended before buffering"),
                Poll::Pending => {
                    if gate.result_taken.load(Ordering::SeqCst) {
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            }
        }
        assert_eq!(
            *requests_seen.lock().unwrap(),
            1,
            "exactly one request may be in flight at the buffering point"
        );
        drop(stream);
        drop(token);

        // Recreated stream: nothing delivered yet, offset must be 0
        // again (premature ack would request 12 and lose [10, 11]).
        let token2 = polling.stop_token();
        let mut stream2 = Box::pin(polling.as_stream());
        assert_eq!(stream2.next().await.unwrap().unwrap().id.0, 10);
        assert_eq!(stream2.next().await.unwrap().unwrap().id.0, 11);
        token2.stop();
        assert!(stream2.next().await.is_none(), "graceful stop ends the stream");
    })
    .await;
    server_handle.abort();
    outcome.expect("controlled-requester drop-after-buffering scenario completes");
}
