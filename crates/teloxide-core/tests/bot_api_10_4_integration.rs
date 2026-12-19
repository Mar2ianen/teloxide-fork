use std::{
    io::{Read, Write},
    net::TcpListener,
    thread,
    time::Duration,
};

use serde_json::{json, Value};
use teloxide_core::{
    outbound::{OutboundPayload, OutboundScope},
    payloads::*,
    prelude::*,
    requests::{HasPayload, InvalidValueReason, Payload, RequestFieldPath, RequestValidationError},
    types::*,
    RequestError,
};

fn round_trip<T>(value: Value) -> T
where
    T: serde::de::DeserializeOwned + serde::Serialize,
{
    let decoded: T = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(serde_json::to_value(&decoded).unwrap(), value);
    decoded
}

#[test]
fn widget_query_variants_keep_nested_discriminators_and_wallet_precision() {
    let wallet = json!({"address":"EQ-wallet", "amount":"123456789012345678901234567890", "public_key":"abcd", "state_init":"AAAA"});
    for query_type in [
        json!({"type":"data", "wallet_card":{"address":"EQ-wallet", "amount":"123456789012345678901234567890", "stickers":[]}}),
        json!({"type":"sign_data", "wallet":wallet, "sign_data":"{\"domain\":\"bot123\"}"}),
        json!({"type":"sent_transaction", "wallet":wallet, "msg_hash":"hash"}),
    ] {
        let _: WidgetQueryType = round_trip(query_type.clone());
        let query = json!({"id":"query", "from":{"id":7,"is_bot":false,"first_name":"User"}, "chat":{"id":7,"type":"private","first_name":"User"}, "message_id":4, "chat_instance":"instance", "type":query_type, "data":"click"});
        let update: Update =
            serde_json::from_value(json!({"update_id":1,"widget_query":query})).unwrap();
        assert!(matches!(update.kind, UpdateKind::WidgetQuery(_)));
        assert_eq!(update.from().unwrap().id, UserId(7));
        assert_eq!(update.chat().unwrap().id, ChatId(7));
        assert_eq!(update.mentioned_users().count(), 1);
        assert_eq!(serde_json::to_value(&update).unwrap()["widget_query"]["type"], query_type);
        let shared: Update = serde_json::from_value(json!({"update_id":2,"shared_widget_query":{"id":"shared-query", "from":{"id":7,"is_bot":false,"first_name":"User"}, "widget_id":"shared", "data":"click", "type":query_type}})).unwrap();
        assert!(matches!(shared.kind, UpdateKind::SharedWidgetQuery(_)));
        assert_eq!(shared.from().unwrap().id, UserId(7));
        assert!(shared.chat().is_none());
        assert_eq!(shared.mentioned_users().count(), 1);
    }
    let inline: WidgetQuery = serde_json::from_value(json!({"id":"q","from":{"id":7,"is_bot":false,"first_name":"User"},"inline_message_id":"inline","chat_instance":"instance","chat_type":"sender","type":{"type":"data"},"data":"x"})).unwrap();
    assert!(inline.chat.is_none());
    assert!(inline.message_id.is_none());
    assert_eq!(inline.chat_type, Some(ChatType::Sender));
    for malformed in [
        json!({}),
        json!({"type":"sign_data","sign_data":"signed"}),
        json!({"type":"sent_transaction","wallet":wallet}),
    ] {
        assert!(serde_json::from_value::<WidgetQueryType>(malformed.clone()).is_err());
        let raw = json!({"update_id":3,"shared_widget_query":{"id":"q","from":{"id":7,"is_bot":false,"first_name":"User"},"widget_id":"w","data":"x","type":malformed}});
        let update: Update = serde_json::from_value(raw.clone()).unwrap();
        assert!(matches!(update.kind, UpdateKind::Error(_)));
        assert_eq!(serde_json::to_value(update).unwrap(), raw);
    }
}

#[test]
fn wallet_card_share_themes_and_service_messages_are_typed() {
    let position = json!({"x_percentage":50.0,"y_percentage":50.0,"width_percentage":20.0,"height_percentage":20.0,"rotation_angle":0.0,"corner_radius_percentage":4.0});
    let _: AreaPosition = round_trip(position.clone());
    let _: StoryAreaPosition = serde_json::from_value(position.clone()).unwrap();
    let card: TonWalletCard = round_trip(
        json!({"address":"EQ-wallet","amount":"18446744073709551616000000000","stickers":[{"position":position,"nft":{"address":"EQ-nft","collection_address":"EQ-collection","index":"184467440737095516160","name":"NFT","description":"description","attributes":[{"trait_type":"Color","value":"Blue"}]}}],"background_nft_address":"EQ-nft"}),
    );
    let chat: ChatFullInfo = serde_json::from_value(json!({"id":7,"type":"private","first_name":"User","accent_color_id":1,"max_reaction_count":1,"accepted_gift_types":{"unlimited_gifts":true,"limited_gifts":true,"unique_gifts":true,"premium_subscription":true},"ton_wallet_card":card,"share_theme":{"type":"emoji","emojis":[{"type":"emoji","emoji":"🦀"},{"type":"custom_emoji","custom_emoji_id":"123"}],"background_backdrop_id":1234567890123i64}})).unwrap();
    assert_eq!(chat.ton_wallet_card.unwrap().amount, "18446744073709551616000000000");
    assert!(matches!(chat.share_theme, Some(ChatShareTheme::Emoji(_))));
    let _: ChatShareThemeBackdrops = round_trip(
        json!({"backdrops":[{"id":1234567890123i64,"name":"Blue","colors":{"center_color":1,"edge_color":2,"symbol_color":3,"text_color":4}}]}),
    );
    for (field, data) in [
        (
            "ton_wallet_transfer",
            json!({"transaction_id":"","peer_address":"EQ-peer","amount":"-123456789012345678901234567890"}),
        ),
        ("paid_messages_waived", json!({})),
    ] {
        let mut value =
            json!({"message_id":1,"date":0,"chat":{"id":7,"type":"private","first_name":"User"}});
        value[field] = data;
        let message: Message = serde_json::from_value(value).unwrap();
        if field == "ton_wallet_transfer" {
            assert_eq!(
                message.ton_wallet_transfer().unwrap().amount,
                "-123456789012345678901234567890"
            );
        } else {
            assert!(message.paid_messages_waived().is_some());
        }
    }
}

#[test]
fn widget_message_captions_and_inline_contents_are_preserved() {
    let message: Message = serde_json::from_value(json!({"message_id":1,"date":0,"chat":{"id":7,"type":"private","first_name":"User"},"widget":{"html":"<p>Hello</p>","id":"shared","width":300,"height":100},"caption":"Caption","caption_entities":[{"type":"bold","offset":0,"length":7}],"show_caption_above_media":true})).unwrap();
    assert_eq!(message.widget().unwrap().id.as_deref(), Some("shared"));
    assert_eq!(message.caption(), Some("Caption"));
    assert_eq!(message.caption_entities().unwrap().len(), 1);
    assert!(message.show_caption_above_media());
    assert!(!message.has_media_spoiler());
    for content in [
        json!({"html":"<p>Hello</p>","caption":"Widget","parse_mode":"HTML"}),
        json!({"widget_id":"shared","chat_data":"","caption":"Widget","parse_mode":"HTML"}),
    ] {
        let _: InputMessageContent = round_trip(content);
    }
}

#[test]
fn ton_rich_quotes_and_new_entities_round_trip() {
    let rich =
        json!({"type":"ton_address","text":{"type":"bold","text":"wallet"},"address":"EQ-wallet"});
    let text: RichText = round_trip(rich.clone());
    assert!(matches!(text, RichText::Object(RichTextObject::TonAddress(_))));
    let quote: TextQuote =
        serde_json::from_value(json!({"text":"wallet","rich_texts":[rich.clone()],"position":0}))
            .unwrap();
    assert_eq!(quote.rich_texts.as_ref().unwrap().len(), 1);
    let mut reply = ReplyParameters::new(MessageId(1));
    reply.quote_rich_texts = Some(vec![text]);
    assert_eq!(serde_json::to_value(reply).unwrap()["quote_rich_texts"], json!([rich]));
    for kind in ["ton_address", "bank_card_number"] {
        let _: MessageEntity = round_trip(json!({"type":kind,"offset":0,"length":6}));
    }
}

#[test]
fn callback_only_replies_omit_receiver_and_schedule_without_ignored_chat() {
    let ephemeral = EphemeralMessageParameters::reply("callback");
    assert_eq!(serde_json::to_value(&ephemeral).unwrap(), json!({"callback_query_id":"callback"}));
    let payload = SendMessage::new("Only you").ephemeral_message_parameters(ephemeral.clone());
    assert_eq!(
        serde_json::to_value(&payload).unwrap(),
        json!({"text":"Only you","ephemeral_message_parameters":{"callback_query_id":"callback"}})
    );
    assert_eq!(payload.outbound_hint().scope, OutboundScope::Global);
    assert_eq!(payload.chat_id(ChatId(7)).outbound_hint().scope, OutboundScope::Global);
    let normal = SendMessage::new("Hello").chat_id(ChatId(7));
    assert_ne!(normal.outbound_hint().scope, OutboundScope::Global);
    let targeted = normal.ephemeral_message_parameters(EphemeralMessageParameters::new(UserId(7)));
    assert_ne!(targeted.outbound_hint().scope, OutboundScope::Global);
}

// Capture actual requests through Bot and reqwest, with deterministic Telegram
// errors. No real bot token or Telegram account is required.
async fn capture<R: Request<Err = RequestError>>(build: impl FnOnce(Bot) -> R) -> Vec<u8> {
    capture_inner(build, false).await
}

async fn capture_send_ref<R: Request<Err = RequestError>>(build: impl FnOnce(Bot) -> R) -> Vec<u8> {
    capture_inner(build, true).await
}

async fn capture_inner<R: Request<Err = RequestError>>(
    build: impl FnOnce(Bot) -> R,
    use_send_ref: bool,
) -> Vec<u8> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut request = Vec::new();
        let mut buffer = [0; 8192];
        loop {
            let size = stream.read(&mut buffer).unwrap();
            assert!(size > 0);
            request.extend_from_slice(&buffer[..size]);
            if let Some(end) = request.windows(4).position(|x| x == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
                if let Some(length) = headers.lines().find_map(|line| {
                    line.strip_prefix("content-length:")
                        .and_then(|s| s.trim().parse::<usize>().ok())
                }) {
                    if request.len() >= end + 4 + length {
                        break;
                    }
                } else if request.ends_with(b"0\r\n\r\n") {
                    break;
                }
            }
        }
        let body = r#"{"ok":false,"error_code":400,"description":"Bad Request: test fixture"}"#;
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
             {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )
        .unwrap();
        request
    });
    let request = build(Bot::new("123:test").set_api_url(url.parse().unwrap()));
    let result = if use_send_ref { request.send_ref().await } else { request.send().await };
    assert!(matches!(result, Err(RequestError::Api(_))));
    server.join().unwrap()
}

fn json_request(request: &[u8], endpoint: &str) -> Value {
    let end = request.windows(4).position(|x| x == b"\r\n\r\n").unwrap();
    let header = String::from_utf8_lossy(&request[..end]);
    assert!(
        header
            .to_ascii_lowercase()
            .starts_with(&format!("post /bot123:test/{} http/1.1", endpoint.to_ascii_lowercase())),
        "{header}"
    );
    serde_json::from_slice(&request[end + 4..]).unwrap()
}

#[tokio::test]
async fn all_new_methods_reach_the_exact_bot_api_endpoints() {
    let request = capture(|bot| {
        bot.send_widget(ChatId(7), "<p>Hello</p>")
            .allow_queries(true)
            .is_shared(true)
            .public_data("{}")
    })
    .await;
    assert_eq!(json_request(&request, "sendWidget")["html"], "<p>Hello</p>");
    let request = capture(|bot| bot.send_shared_widget(ChatId(7), "shared").chat_data("")).await;
    assert_eq!(json_request(&request, "sendSharedWidget")["chat_data"], "");
    let request = capture(|bot| bot.answer_widget_query("query").data("")).await;
    assert_eq!(
        json_request(&request, "answerWidgetQuery"),
        json!({"widget_query_id":"query","data":""})
    );
    let request = capture(|bot| {
        bot.edit_message_widget_data(ChatId(7), MessageId(9)).public_data("").chat_data("{}")
    })
    .await;
    assert_eq!(
        json_request(&request, "editMessageWidgetData"),
        json!({"chat_id":7,"message_id":9,"public_data":"","chat_data":"{}"})
    );
    let request = capture(|bot| bot.edit_message_widget_data_inline("inline").chat_data("")).await;
    assert_eq!(
        json_request(&request, "editMessageWidgetData"),
        json!({"inline_message_id":"inline","chat_data":""})
    );
    let request = capture(|bot| bot.edit_shared_widget_data("shared", "").cache_time(5)).await;
    assert_eq!(
        json_request(&request, "editSharedWidgetData"),
        json!({"widget_id":"shared","public_data":"","cache_time":5})
    );
    let request = capture(|bot| bot.get_chat_share_theme_backdrops()).await;
    assert_eq!(json_request(&request, "getChatShareThemeBackdrops"), json!({}));
    let request = capture(|bot| bot.get_unique_gift("Gift-123")).await;
    assert_eq!(json_request(&request, "getUniqueGift"), json!({"name":"Gift-123"}));
    let request = capture(|bot| {
        bot.delete_business_account_gift(
            BusinessConnectionId("business".into()),
            OwnedGiftId("gift".into()),
        )
    })
    .await;
    assert_eq!(
        json_request(&request, "deleteBusinessAccountGift"),
        json!({"business_connection_id":"business","owned_gift_id":"gift"})
    );
    assert_eq!(EditMessageWidgetDataInline::NAME, "EditMessageWidgetDataInline");
}

#[tokio::test]
async fn callback_only_json_and_multipart_replies_keep_the_wire_shape() {
    let request = capture(|bot| {
        bot.send_message("Only you")
            .ephemeral_message_parameters(EphemeralMessageParameters::reply("callback"))
    })
    .await;
    let body = json_request(&request, "sendMessage");
    assert!(body.get("chat_id").is_none());
    assert_eq!(body["ephemeral_message_parameters"], json!({"callback_query_id":"callback"}));
    let request = capture(|bot| {
        bot.send_photo(InputFile::memory("file bytes").file_name("photo.png"))
            .ephemeral_message_parameters(EphemeralMessageParameters::reply("callback"))
    })
    .await;
    let body = String::from_utf8(request).unwrap();
    assert!(body.to_ascii_lowercase().starts_with("post /bot123:test/sendphoto http/1.1"));
    assert!(body.contains("multipart/form-data"));
    assert!(!body.contains("name=\"chat_id\""));
    assert!(!body.contains("receiver_user_id"));
    assert!(body.contains("{\"callback_query_id\":\"callback\"}"));
    assert_eq!(body.matches("attach://").count(), 1);
    assert_eq!(body.matches("filename=\"photo.png\"").count(), 1);
    assert_eq!(body.matches("file bytes").count(), 1);
}

#[tokio::test]
#[cfg(all(feature = "cache_me", feature = "trace_adaptor", feature = "erased"))]
async fn widget_and_verification_formatting_survives_the_adaptor_stack() {
    let request = capture(|bot| {
        bot.cache_me()
            .trace(teloxide_core::adaptors::trace::Settings::empty())
            .parse_mode(ParseMode::Html)
            .erase()
            .send_widget(ChatId(7), "<p>Hello</p>")
            .caption("<b>Caption</b>")
    })
    .await;
    assert_eq!(json_request(&request, "sendWidget")["parse_mode"], "HTML");
    let request = capture(|bot| {
        bot.parse_mode(ParseMode::Html)
            .erase()
            .send_shared_widget(ChatId(7), "shared")
            .caption("<b>Caption</b>")
    })
    .await;
    assert_eq!(json_request(&request, "sendSharedWidget")["parse_mode"], "HTML");
    let request = capture(|bot| {
        bot.parse_mode(ParseMode::Html)
            .erase()
            .verify_user(UserId(7))
            .custom_description("<a href=\"https://example.com\">Verified</a>")
    })
    .await;
    assert_eq!(json_request(&request, "verifyUser")["custom_description_parse_mode"], "HTML");
    let request = capture(|bot| {
        bot.parse_mode(ParseMode::Html)
            .erase()
            .verify_chat(ChatId(7))
            .custom_description("Verified")
            .custom_description_parse_mode(ParseMode::MarkdownV2)
    })
    .await;
    assert_eq!(json_request(&request, "verifyChat")["custom_description_parse_mode"], "MarkdownV2");
    // A cached media result can override its message content with a widget too.
    let result:InlineQueryResult=serde_json::from_value(json!({"type":"photo","id":"result","photo_file_id":"file","input_message_content":{"html":"<p>Hello</p>","caption":"<b>Widget</b>"}})).unwrap();
    let request = capture(|bot| {
        bot.parse_mode(ParseMode::Html)
            .erase()
            .answer_inline_query(InlineQueryId("query".into()), [result])
    })
    .await;
    let body = String::from_utf8(request).unwrap();
    assert!(body.contains("\"input_message_content\":{\"html\":\"<p>Hello</p>\""));
    assert!(body.contains("\"parse_mode\":\"HTML\""));
}

#[test]
fn every_ephemeral_send_payload_can_omit_chat_id() {
    fn check<T: serde::Serialize>(payload: T) {
        let value = serde_json::to_value(payload).unwrap();
        assert!(value.get("chat_id").is_none(), "{value}");
        assert_eq!(value["ephemeral_message_parameters"], json!({"callback_query_id":"callback"}));
    }
    let e = EphemeralMessageParameters::reply("callback");
    let file = || InputFile::file_id(FileId("file".into()));
    check(SendMessage::new("text").ephemeral_message_parameters(e.clone()));
    check(
        SendRichMessage::new(InputRichMessage::html("<b>text</b>"))
            .ephemeral_message_parameters(e.clone()),
    );
    check(SendAnimation::new(file()).ephemeral_message_parameters(e.clone()));
    check(SendAudio::new(file()).ephemeral_message_parameters(e.clone()));
    check(SendDocument::new(file()).ephemeral_message_parameters(e.clone()));
    check(SendPhoto::new(file()).ephemeral_message_parameters(e.clone()));
    check(SendSticker::new(file()).ephemeral_message_parameters(e.clone()));
    check(SendVideo::new(file()).ephemeral_message_parameters(e.clone()));
    check(SendVideoNote::new(file()).ephemeral_message_parameters(e.clone()));
    check(SendVoice::new(file()).ephemeral_message_parameters(e.clone()));
    check(SendLivePhoto::new(file(), file()).ephemeral_message_parameters(e.clone()));
    check(SendContact::new("+123", "User").ephemeral_message_parameters(e.clone()));
    check(SendLocation::new(0.0, 0.0).ephemeral_message_parameters(e.clone()));
    check(SendVenue::new(0.0, 0.0, "Venue", "Address").ephemeral_message_parameters(e));
}

#[test]
fn malformed_widget_input_never_falls_back_to_another_message_shape() {
    for value in [
        json!({"html":"<p>Widget</p>","widget_id":"shared"}),
        json!({"html":"<p>Widget</p>","message_text":"text"}),
        json!({"widget_id":null,"message_text":"text"}),
        json!({"html":123}),
        json!({"html":"<p>Widget</p>","rich_message":{"html":"<b>Rich</b>"}}),
        json!({"widget_id":"shared","rich_message":{"html":"<b>Rich</b>"}}),
    ] {
        assert!(serde_json::from_value::<InputMessageContent>(value).is_err());
    }
}

#[test]
fn unique_gift_theme_and_external_widget_reply_decode() {
    let sticker = json!({"file_id":"file","file_unique_id":"unique","type":"regular","width":1,"height":1,"is_animated":false,"is_video":false,"file_size":1});
    let gift = json!({"base_name":"Gift","gift_id":"gift-1","name":"Gift-1","number":1,"model":{"name":"Model","sticker":sticker,"rarity_per_mille":1},"symbol":{"name":"Symbol","sticker":sticker,"rarity_per_mille":1},"backdrop":{"name":"Backdrop","rarity_per_mille":1,"colors":{"center_color":1,"edge_color":2,"symbol_color":3,"text_color":4}}});
    let canonical = json!({"type":"unique_gift","gift":gift});
    let theme: ChatShareTheme = round_trip(canonical.clone());
    assert!(matches!(theme, ChatShareTheme::UniqueGift(_)));

    // Explicit old defaults remain valid input, but canonical output omits
    // them on both nested stickers. All other fields must still round-trip.
    let mut legacy = canonical.clone();
    for component in ["model", "symbol"] {
        let sticker = &mut legacy["gift"][component]["sticker"];
        sticker["needs_repainting"] = json!(false);
        sticker["premium_animation"] = Value::Null;
    }
    let decoded: ChatShareTheme = serde_json::from_value(legacy).unwrap();
    assert_eq!(serde_json::to_value(decoded).unwrap(), canonical);

    let mut repainted = canonical;
    repainted["gift"]["model"]["sticker"]["needs_repainting"] = json!(true);
    let _: ChatShareTheme = round_trip(repainted);
    let reply:ExternalReplyInfo=serde_json::from_value(json!({"origin":{"type":"user","date":0,"sender_user":{"id":7,"is_bot":false,"first_name":"User"}},"widget":{"html":"<p>Widget</p>"}})).unwrap();
    assert!(matches!(reply.kind, Some(ExternalReplyInfoKind::Widget(_))));
}

// Exercise the generated Payload::validate hooks, not just the common
// predicate.
macro_rules! for_each_ephemeral_send {
    ($bot:ident, $check:ident) => {{
        let file = || InputFile::memory("upload bytes").file_name("media.bin");
        $check!($bot.send_message("Hello"));
        $check!($bot.send_rich_message(InputRichMessage::html("<b>Hello</b>")));
        $check!($bot.send_animation(file()));
        $check!($bot.send_audio(file()));
        $check!($bot.send_contact("+123", "User"));
        $check!($bot.send_document(file()));
        $check!($bot.send_live_photo(file(), file()));
        $check!($bot.send_location(0.0, 0.0));
        $check!($bot.send_photo(file()));
        $check!($bot.send_sticker(file()));
        $check!($bot.send_venue(0.0, 0.0, "Venue", "Address"));
        $check!($bot.send_video(file()));
        $check!($bot.send_video_note(file()));
        $check!($bot.send_voice(file()));
    }};
}

#[test]
fn all_ephemeral_sends_accept_normal_targeted_and_callback_only_delivery() {
    use teloxide_core::requests::HasPayload;
    let bot = Bot::new("123:test");
    macro_rules! check {
        ($request:expr) => {{
            let request = $request.chat_id(ChatId(7));
            assert_eq!(Payload::validate(request.payload_ref()), Ok(()));
            let request = $request
                .chat_id(ChatId(7))
                .ephemeral_message_parameters(EphemeralMessageParameters::new(UserId(7)));
            assert_eq!(Payload::validate(request.payload_ref()), Ok(()));
            let request = $request.chat_id(ChatId(7)).ephemeral_message_parameters(
                EphemeralMessageParameters::new(UserId(7)).callback_query_id("callback"),
            );
            assert_eq!(Payload::validate(request.payload_ref()), Ok(()));
            let request = $request
                .ephemeral_message_parameters(EphemeralMessageParameters::reply("callback"));
            assert_eq!(Payload::validate(request.payload_ref()), Ok(()));
            let request = $request
                .chat_id(ChatId(7))
                .ephemeral_message_parameters(EphemeralMessageParameters::reply("callback"));
            assert_eq!(Payload::validate(request.payload_ref()), Ok(()));
        }};
    }
    for_each_ephemeral_send!(bot, check);
}

fn assert_target_rejected<R: Request<Err = RequestError>>(
    request: R,
    path: &'static str,
    reason: InvalidValueReason,
) -> impl std::future::Future<Output = ()> {
    // Bound the matrix test's async frame on default test-thread stacks.
    Box::pin(async move {
        let expected =
            RequestValidationError::InvalidValue { path: RequestFieldPath::field(path), reason };
        // Both immutable and consuming transports must validate before serialization,
        // attachment preparation or HTTP dispatch (JSON and multipart).
        let result = tokio::time::timeout(Duration::from_secs(1), request.send_ref())
            .await
            .expect("send_ref must fail preflight without waiting for HTTP");
        match result {
            Err(RequestError::Validation(error)) => assert_eq!(error, expected),
            _ => panic!("expected send_ref validation error at {path}"),
        }
        let result = tokio::time::timeout(Duration::from_secs(1), request.send())
            .await
            .expect("send must fail preflight without waiting for HTTP");
        match result {
            Err(RequestError::Validation(error)) => assert_eq!(error, expected),
            _ => panic!("expected send validation error at {path}"),
        }
    })
}

#[tokio::test]
async fn all_ephemeral_sends_reject_invalid_targets_without_contacting_http() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let bot = Bot::new("123:test")
        .set_api_url(format!("http://{}", listener.local_addr().unwrap()).parse().unwrap());
    macro_rules! check {
        ($request:expr) => {{
            assert_target_rejected(
                $request,
                "chat_id",
                InvalidValueReason::MustHaveChatOrCallbackReply,
            )
            .await;
            assert_target_rejected(
                $request.ephemeral_message_parameters(EphemeralMessageParameters::new(UserId(7))),
                "chat_id",
                InvalidValueReason::MustHaveChatOrCallbackReply,
            )
            .await;
            assert_target_rejected(
                $request.ephemeral_message_parameters(
                    EphemeralMessageParameters::new(UserId(7)).callback_query_id("callback"),
                ),
                "chat_id",
                InvalidValueReason::MustHaveChatOrCallbackReply,
            )
            .await;
            let empty = EphemeralMessageParameters {
                receiver_user_id: None,
                callback_query_id: None,
                replace_callback_query_message: None,
            };
            assert_target_rejected(
                $request.ephemeral_message_parameters(empty.clone()),
                "ephemeral_message_parameters",
                InvalidValueReason::MustHaveReceiverOrCallback,
            )
            .await;
            assert_target_rejected(
                $request.chat_id(ChatId(7)).ephemeral_message_parameters(empty),
                "ephemeral_message_parameters",
                InvalidValueReason::MustHaveReceiverOrCallback,
            )
            .await;
        }};
    }
    for_each_ephemeral_send!(bot, check);
    match listener.accept() {
        Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock),
        Ok(_) => panic!("an invalid send reached the HTTP listener"),
    }
}

fn multipart_field<'a>(request: &'a [u8], name: &str) -> Option<&'a str> {
    let request = std::str::from_utf8(request).unwrap();
    let (headers, body) = request.split_once("\r\n\r\n").unwrap();
    assert!(headers.contains("multipart/form-data"), "{headers}");
    let marker = format!("; name=\"{name}\"");
    body.split("\r\n--").find_map(|part| {
        let (headers, value) = part.split_once("\r\n\r\n")?;
        headers.lines().any(|header| header.ends_with(&marker)).then_some(value)
    })
}

#[tokio::test]
async fn default_parse_mode_respects_explicit_entities_on_send_message() {
    for (entities, explicit_parse, expected_mode) in [
        (None, false, Some("HTML")),
        (Some(vec![]), false, None),
        (Some(vec![MessageEntity::bold(0, 7)]), false, None),
        (Some(vec![]), true, Some("MarkdownV2")),
        (Some(vec![MessageEntity::bold(0, 7)]), true, Some("MarkdownV2")),
        (None, true, Some("MarkdownV2")),
    ] {
        let expected_entities = entities.as_ref().map(|entities| json!(entities));
        let request = capture(|bot| {
            let mut request =
                bot.parse_mode(ParseMode::Html).send_message("fixture").chat_id(ChatId(7));
            if let Some(entities) = entities {
                request = request.entities(entities);
            }
            if explicit_parse {
                request = request.parse_mode(ParseMode::MarkdownV2);
            }
            request
        })
        .await;
        let payload = json_request(&request, "sendMessage");
        assert_eq!(payload.get("parse_mode").and_then(Value::as_str), expected_mode);
        assert_eq!(payload.get("entities"), expected_entities.as_ref());
    }
}

#[tokio::test]
async fn default_parse_mode_visits_each_media_caption_independently() {
    let photo =
        || InputMediaPhoto::new(InputFile::file_id(FileId("fixture".into()))).caption("caption");
    let request = capture(|bot| {
        bot.parse_mode(ParseMode::Html).send_media_group(
            ChatId(7),
            [
                teloxide_core::types::InputMediaGroupItem::Photo(
                    photo().caption_entities(Vec::<MessageEntity>::new()),
                ),
                teloxide_core::types::InputMediaGroupItem::Photo(photo()),
                teloxide_core::types::InputMediaGroupItem::Photo(
                    photo()
                        .caption_entities([MessageEntity::bold(0, 7)])
                        .parse_mode(ParseMode::MarkdownV2),
                ),
            ],
        )
    })
    .await;
    let media: Value = serde_json::from_str(multipart_field(&request, "media").unwrap()).unwrap();
    assert_eq!(media[0]["caption_entities"], json!([]));
    assert!(media[0].get("parse_mode").is_none());
    assert_eq!(media[1]["parse_mode"], "HTML");
    assert_eq!(media[2]["parse_mode"], "MarkdownV2");
    assert_eq!(media[2]["caption_entities"][0]["type"], "bold");
}

#[tokio::test]
async fn default_parse_mode_visits_each_media_group_kind_caption() {
    // #137 review: the parse-mode adaptor visitor must reach the
    // caption of every permitted media-group kind (not only Photo),
    // independently per item, and explicit caption_entities (even
    // empty) must suppress the default for that item only.
    fn fid(id: &str) -> InputFile {
        InputFile::file_id(FileId(id.into()))
    }
    fn live_photo(with_entities: bool) -> InputMediaGroupItem {
        let mut live = InputMediaLivePhoto::new(fid("live-video"), fid("live-photo"));
        live.caption = Some("caption".into());
        if with_entities {
            live.caption_entities = Some(Vec::new());
        }
        InputMediaGroupItem::from(live)
    }
    fn items(with_entities: bool) -> Vec<InputMediaGroupItem> {
        let photo = InputMediaPhoto::new(fid("photo")).caption("caption");
        let photo =
            if with_entities { photo.caption_entities(Vec::<MessageEntity>::new()) } else { photo };
        let video = InputMediaVideo::new(fid("video")).caption("caption");
        let video =
            if with_entities { video.caption_entities(Vec::<MessageEntity>::new()) } else { video };
        let audio = InputMediaAudio::new(fid("audio")).caption("caption");
        let audio =
            if with_entities { audio.caption_entities(Vec::<MessageEntity>::new()) } else { audio };
        let document = InputMediaDocument::new(fid("document")).caption("caption");
        let document = if with_entities {
            document.caption_entities(Vec::<MessageEntity>::new())
        } else {
            document
        };
        vec![
            InputMediaGroupItem::from(photo),
            live_photo(with_entities),
            InputMediaGroupItem::from(video),
            InputMediaGroupItem::from(audio),
            InputMediaGroupItem::from(document),
        ]
    }

    // A visual album may mix photo, live photo and video. Audio and
    // documents must each stay within their own homogeneous album.
    let defaults = items(false);
    let explicit = items(true);
    for indices in [&[0, 1, 2][..], &[3][..], &[4][..]] {
        let album: Vec<_> = indices
            .iter()
            .map(|&i| defaults[i].clone())
            .chain(indices.iter().map(|&i| explicit[i].clone()))
            .collect();
        let request =
            capture(|bot| bot.parse_mode(ParseMode::Html).send_media_group(ChatId(7), album)).await;
        let media: Value =
            serde_json::from_str(multipart_field(&request, "media").unwrap()).unwrap();
        let media = media.as_array().unwrap();
        assert_eq!(media.len(), indices.len() * 2);
        let kinds = ["photo", "live_photo", "video", "audio", "document"];
        for (pair, &index) in indices.iter().enumerate() {
            let default = &media[pair];
            let explicit = &media[pair + indices.len()];
            assert_eq!(default["type"], kinds[index]);
            assert_eq!(explicit["type"], kinds[index]);
            assert_eq!(default["parse_mode"], "HTML", "default must visit {default}");
            assert!(default.get("caption_entities").is_none());
            assert!(explicit.get("parse_mode").is_none(), "entities suppress default: {explicit}");
            assert_eq!(explicit["caption_entities"], json!([]));
        }
    }
}

#[tokio::test]
async fn default_parse_mode_visits_inline_captions_and_override_content_independently() {
    let results = [
        json!({"type":"photo","id":"photo","photo_file_id":"file","caption":"caption","caption_entities":[],
            "input_message_content":{"message_text":"text"}}),
        json!({"type":"article","id":"text","title":"title",
            "input_message_content":{"message_text":"text","entities":[]}}),
        json!({"type":"article","id":"widget","title":"title",
            "input_message_content":{"html":"<p>widget</p>","caption":"caption","caption_entities":[]}}),
        json!({"type":"article","id":"shared","title":"title",
            "input_message_content":{"widget_id":"widget","caption":"caption","parse_mode":"MarkdownV2","caption_entities":[]}}),
    ].map(|result| serde_json::from_value::<InlineQueryResult>(result).unwrap());
    let request = capture(|bot| {
        bot.parse_mode(ParseMode::Html)
            .answer_inline_query(InlineQueryId("fixture".into()), results)
    })
    .await;
    let results: Value =
        serde_json::from_str(multipart_field(&request, "results").unwrap()).unwrap();
    assert!(results[0].get("parse_mode").is_none());
    assert_eq!(results[0]["caption_entities"], json!([]));
    assert_eq!(results[0]["input_message_content"]["parse_mode"], "HTML");
    assert!(results[1]["input_message_content"].get("parse_mode").is_none());
    assert_eq!(results[1]["input_message_content"]["entities"], json!([]));
    assert!(results[2]["input_message_content"].get("parse_mode").is_none());
    assert_eq!(results[2]["input_message_content"]["caption_entities"], json!([]));
    assert_eq!(results[3]["input_message_content"]["parse_mode"], "MarkdownV2");
}

#[tokio::test]
async fn default_parse_mode_visits_checklist_title_and_tasks_but_not_poll_question() {
    // Checklist slice of #390: each task's parse mode is visited
    // independently, gated on that task's own entities; an explicit
    // mode wins and explicit entities (including empty) suppress the
    // default. The title keeps its existing rule, independently.
    let task = |id, parse_mode, text_entities| InputChecklistTask {
        id: ChecklistTaskId(id),
        text: "task".into(),
        parse_mode,
        text_entities,
    };
    let checklist = |title_entities| InputChecklist {
        title: "title".into(),
        title_entities,
        parse_mode: None,
        tasks: vec![
            task(1, None, None),
            task(2, None, Some(vec![])),
            task(3, None, Some(vec![MessageEntity::bold(0, 4)])),
            task(4, Some(ParseMode::MarkdownV2), None),
        ],
        others_can_add_tasks: false,
        others_can_mark_tasks_as_done: false,
    };
    let expected_task_modes: [Option<&str>; 4] = [Some("HTML"), None, None, Some("MarkdownV2")];
    let assert_checklist_wire = |request: &[u8], endpoint: &str, expected_mode: Option<&str>| {
        let payload = json_request(request, endpoint);
        let checklist = &payload["checklist"];
        assert_eq!(checklist.get("parse_mode").and_then(Value::as_str), expected_mode);
        let modes: Vec<Option<&str>> = checklist["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|task| task.get("parse_mode").and_then(Value::as_str))
            .collect();
        assert_eq!(modes, expected_task_modes);
    };
    for (title_entities, expected_mode) in [(None, Some("HTML")), (Some(vec![]), None)] {
        let request = capture(|bot| {
            bot.parse_mode(ParseMode::Html).send_checklist(
                BusinessConnectionId("fixture".into()),
                ChatId(7),
                checklist(title_entities.clone()),
            )
        })
        .await;
        assert_checklist_wire(&request, "sendChecklist", expected_mode);

        // Same precedence on the send_ref path.
        let request = capture_send_ref(|bot| {
            bot.parse_mode(ParseMode::Html).send_checklist(
                BusinessConnectionId("fixture".into()),
                ChatId(7),
                checklist(title_entities.clone()),
            )
        })
        .await;
        assert_checklist_wire(&request, "sendChecklist", expected_mode);

        for use_send_ref in [false, true] {
            let build = |bot: Bot| {
                bot.parse_mode(ParseMode::Html).edit_message_checklist(
                    BusinessConnectionId("fixture".into()),
                    ChatId(7),
                    MessageId(8),
                    checklist(title_entities.clone()),
                )
            };
            let request =
                if use_send_ref { capture_send_ref(build).await } else { capture(build).await };
            assert_checklist_wire(&request, "editMessageChecklist", expected_mode);
        }
    }
    for (explanation_entities, description_entities, expected_mode, description_mode) in
        [(None, Some(vec![]), Some("HTML"), None), (Some(vec![]), None, None, Some("HTML"))]
    {
        let request = capture(|bot| {
            let request = bot
                .parse_mode(ParseMode::Html)
                .send_poll(
                    ChatId(7),
                    "question",
                    [InputPollOption::new("one"), InputPollOption::new("two")],
                )
                .explanation("explanation")
                .description("description");
            let request = if let Some(entities) = description_entities {
                request.description_entities(entities)
            } else {
                request
            };
            if let Some(entities) = explanation_entities {
                request.explanation_entities(entities)
            } else {
                request
            }
        })
        .await;
        assert_eq!(multipart_field(&request, "explanation_parse_mode"), expected_mode);
        assert!(multipart_field(&request, "question_parse_mode").is_none());
        assert_eq!(multipart_field(&request, "description_parse_mode"), description_mode);
        if expected_mode.is_none() {
            assert_eq!(multipart_field(&request, "explanation_entities"), Some("[]"));
        }
    }
}

#[tokio::test]
async fn guest_default_preserves_explicit_fields_on_both_send_paths() {
    for capture_by_ref in [false, true] {
        for (explicit, expected) in [
            (json!({}), Some("HTML")),
            (json!({"entities":[]}), None),
            (json!({"entities":[{"type":"bold","offset":0,"length":4}]}), None),
            (json!({"parse_mode":"MarkdownV2"}), Some("MarkdownV2")),
        ] {
            let mut content = explicit;
            content["message_text"] = json!("text");
            let build = |bot: Bot| {
                let result = serde_json::from_value(json!({
                    "type":"article","id":"query-result","title":"title",
                    "input_message_content":content
                }))
                .unwrap();
                bot.parse_mode(ParseMode::Html).answer_guest_query("guest-id", result)
            };
            let request =
                if capture_by_ref { capture_send_ref(build).await } else { capture(build).await };
            let result: Value =
                serde_json::from_str(multipart_field(&request, "result").unwrap()).unwrap();
            assert_eq!(result["input_message_content"]["parse_mode"].as_str(), expected);
        }
    }
}

#[tokio::test]
async fn default_parse_mode_inline_delegate_wire_matrix() {
    // All four public routes share the same result traversal, including both
    // top-level and nested formatting. Guest construction timing is covered
    // separately (replacement is not rewritten).
    let cases = [
        (json!({}), json!({}), Some("HTML"), Some("HTML")),
        (json!({"caption_entities":[]}), json!({}), None, Some("HTML")),
        (
            json!({"parse_mode":"MarkdownV2"}),
            json!({"entities":[{"type":"bold","offset":0,"length":4}]}),
            Some("MarkdownV2"),
            None,
        ),
        (
            json!({}),
            json!({"parse_mode":"MarkdownV2","entities":[]}),
            Some("HTML"),
            Some("MarkdownV2"),
        ),
    ];
    for use_send_ref in [false, true] {
        for (outer, nested, outer_mode, inner_mode) in &cases {
            for endpoint in [
                "answerInlineQuery",
                "answerGuestQuery",
                "answerWebAppQuery",
                "savePreparedInlineMessage",
            ] {
                let mut wire = outer.clone();
                wire["type"] = json!("photo");
                wire["id"] = json!("fixture");
                wire["photo_file_id"] = json!("cached-photo");
                wire["caption"] = json!("caption");
                wire["input_message_content"] = nested.clone();
                wire["input_message_content"]["message_text"] = json!("text");
                let result = serde_json::from_value::<InlineQueryResult>(wire).unwrap();
                macro_rules! capture_route {
                    (|$bot:ident| $request:expr) => {{
                        let build = |bot: Bot| {
                            let $bot = bot.parse_mode(ParseMode::Html);
                            $request
                        };
                        if use_send_ref {
                            capture_send_ref(build).await
                        } else {
                            capture(build).await
                        }
                    }};
                }
                let request = match endpoint {
                    "answerInlineQuery" => {
                        capture_route!(|bot| bot
                            .answer_inline_query(InlineQueryId("fixture".into()), [result],))
                    }
                    "answerGuestQuery" => {
                        capture_route!(|bot| bot.answer_guest_query("fixture", result))
                    }
                    "answerWebAppQuery" => {
                        capture_route!(|bot| bot.answer_web_app_query("fixture", result))
                    }
                    "savePreparedInlineMessage" => {
                        capture_route!(|bot| bot.save_prepared_inline_message(UserId(1), result))
                    }
                    _ => unreachable!(),
                };
                assert!(
                    String::from_utf8_lossy(&request).to_ascii_lowercase().starts_with(&format!(
                        "post /bot123:test/{} http/1.1",
                        endpoint.to_ascii_lowercase()
                    )),
                    "{endpoint} send_ref={use_send_ref}"
                );
                let field = if endpoint == "answerInlineQuery" { "results" } else { "result" };
                let parsed: Value =
                    serde_json::from_str(multipart_field(&request, field).unwrap()).unwrap();
                let result = if endpoint == "answerInlineQuery" { &parsed[0] } else { &parsed };
                let content = &result["input_message_content"];
                assert_eq!(
                    (result["parse_mode"].as_str(), content["parse_mode"].as_str()),
                    (*outer_mode, *inner_mode),
                    "{endpoint} send_ref={use_send_ref} result={result}"
                );
                assert_eq!(result.get("caption_entities"), outer.get("caption_entities"));
                assert_eq!(content.get("entities"), nested.get("entities"));
            }
        }
    }
}

#[tokio::test]
async fn default_parse_mode_poll_preserves_explicit_restricted_positions() {
    for use_send_ref in [false, true] {
        for explicit_question in [false, true] {
            let build = |bot: Bot| {
                let request = bot
                    .parse_mode(ParseMode::Html)
                    .send_poll(
                        ChatId(7),
                        "Question",
                        [
                            InputPollOption::new("One"),
                            InputPollOption::new("Two").text_parse_mode(ParseMode::MarkdownV2),
                            InputPollOption::new("Three")
                                .text_entities(Vec::<MessageEntity>::new()),
                        ],
                    )
                    .type_(PollType::Quiz)
                    .correct_option_ids([0])
                    .description("description")
                    .explanation("explanation")
                    .explanation_entities(Vec::<MessageEntity>::new());
                if explicit_question {
                    request.question_parse_mode(ParseMode::MarkdownV2)
                } else {
                    request
                }
            };
            let request =
                if use_send_ref { capture_send_ref(build).await } else { capture(build).await };
            assert_eq!(
                multipart_field(&request, "question_parse_mode"),
                explicit_question.then_some("MarkdownV2")
            );
            assert_eq!(multipart_field(&request, "description_parse_mode"), Some("HTML"));
            assert!(multipart_field(&request, "explanation_parse_mode").is_none());
            assert_eq!(multipart_field(&request, "explanation_entities"), Some("[]"));
            let options: Value =
                serde_json::from_str(multipart_field(&request, "options").unwrap()).unwrap();
            assert_eq!(
                options,
                json!([
                    {"text":"One"},
                    {"text":"Two","text_parse_mode":"MarkdownV2"},
                    {"text":"Three","text_entities":[]}
                ]),
                "send_ref={use_send_ref} explicit_question={explicit_question}"
            );
        }
    }
}

#[tokio::test]
async fn guest_result_replacement_is_not_rewritten_at_send_time() {
    use teloxide_core::requests::HasPayload as _;

    for capture_by_ref in [false, true] {
        for replacement_entities in [None, Some(json!([]))] {
            let build = |bot: Bot| {
                let result = |id, content| {
                    serde_json::from_value(json!({
                        "type":"article","id":id,"title":"title","input_message_content":content
                    }))
                    .unwrap()
                };
                let mut request = bot.parse_mode(ParseMode::Html).answer_guest_query(
                    "guest-id",
                    result("original", json!({"message_text":"original"})),
                );
                let mut content = json!({"message_text":"replacement text"});
                if let Some(entities) = &replacement_entities {
                    content["entities"] = entities.clone();
                }
                request.payload_mut().result = result("replacement", content);
                request
            };
            let request =
                if capture_by_ref { capture_send_ref(build).await } else { capture(build).await };
            let result: Value =
                serde_json::from_str(multipart_field(&request, "result").unwrap()).unwrap();
            assert_eq!(result["id"], "replacement");
            let content = &result["input_message_content"];
            assert_eq!(content["message_text"], "replacement text");
            assert_eq!(content.get("entities"), replacement_entities.as_ref());
            // A replacement with no entities would receive HTML under
            // send-time defaulting. Neither send path should rewrite it.
            assert!(content.get("parse_mode").is_none());
        }
    }
}

#[tokio::test]
async fn remaining_inline_requests_use_canonical_unsuffixed_endpoints() {
    // The text/caption and widget-data variants already have dedicated
    // loopback checks. Cover the remaining five without changing transport.
    let request = capture(|bot| bot.edit_message_live_location_inline("inline", 1.25, 2.5)).await;
    assert_eq!(
        json_request(&request, "editMessageLiveLocation"),
        json!({"inline_message_id":"inline","latitude":1.25,"longitude":2.5})
    );

    let request = capture(|bot| bot.stop_message_live_location_inline("inline")).await;
    assert_eq!(
        json_request(&request, "stopMessageLiveLocation"),
        json!({"inline_message_id":"inline"})
    );

    let request = capture(|bot| bot.edit_message_reply_markup_inline("inline")).await;
    assert_eq!(
        json_request(&request, "editMessageReplyMarkup"),
        json!({"inline_message_id":"inline"})
    );

    let request = capture(|bot| bot.set_game_score_inline(UserId(7), 12, "inline")).await;
    assert_eq!(
        json_request(&request, "setGameScore"),
        json!({"inline_message_id":"inline","user_id":7,"score":12})
    );

    let request = capture(|bot| {
        let photo = InputMediaPhoto::new(InputFile::file_id(FileId("existing-photo".into())));
        bot.edit_message_media_inline("inline", InputMedia::Photo(photo))
    })
    .await;
    let request_line = request.split(|&byte| byte == b'\r').next().unwrap();
    assert_eq!(request_line.to_ascii_lowercase(), b"post /bot123:test/editmessagemedia http/1.1");
    assert_eq!(multipart_field(&request, "inline_message_id"), Some("inline"));
    assert_eq!(multipart_field(&request, "chat_id"), None);
    assert_eq!(multipart_field(&request, "message_id"), None);
    assert_eq!(
        serde_json::from_str::<Value>(multipart_field(&request, "media").unwrap()).unwrap(),
        json!({"type":"photo","media":"existing-photo"})
    );
}

fn ephemeral_text_rich_photo(file: InputFile) -> InputRichMessage {
    InputRichMessage::html(r#"<img src="tg://photo?id=cover">"#).media([
        InputRichMessageMedia::new(
            "cover",
            InputRichMessageMediaContent::Photo(InputMediaPhoto::new(file)),
        ),
    ])
}

#[tokio::test]
async fn ephemeral_text_json_rejects_local_uploads_and_preserves_remote_references() {
    struct LocalFile(std::path::PathBuf);
    impl Drop for LocalFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    let path = LocalFile(
        std::env::temp_dir()
            .join(format!("teloxide-ephemeral-text-fixture-{}.png", std::process::id())),
    );
    let mut local_file = std::fs::File::create_new(&path.0).unwrap();
    local_file.write_all(b"ordinary-local-rich-bytes").unwrap();
    drop(local_file);

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let bot = Bot::new("123:test").set_api_url(url.parse().unwrap());
    let request: teloxide_core::requests::JsonRequest<EditEphemeralMessageText> = bot
        .edit_ephemeral_message_text(ChatId(7), UserId(7), 12)
        .rich_message(ephemeral_text_rich_photo(InputFile::file(path.0.clone())));
    assert!(request.payload_ref().validate().is_ok());

    async fn assert_local_rejection<F>(future: F)
    where
        F: std::future::Future<Output = Result<True, RequestError>>,
    {
        let result = tokio::time::timeout(Duration::from_secs(3), future).await.unwrap();
        assert!(matches!(
            result,
            Err(RequestError::Validation(RequestValidationError::DirectUploadNotAllowed { path }))
                if path == RequestFieldPath::field("rich_message")
        ));
    }
    assert_local_rejection(request.send_ref()).await;
    assert_local_rejection(request.send()).await;
    assert_eq!(listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);

    for (file, expected) in [
        (InputFile::file_id(FileId("fixture-file".into())), "fixture-file"),
        (
            InputFile::url("https://example.test/cover.png".parse().unwrap()),
            "https://example.test/cover.png",
        ),
    ] {
        let captured = capture_send_ref(|bot| {
            bot.edit_ephemeral_message_text(ChatId(7), UserId(7), 12)
                .rich_message(ephemeral_text_rich_photo(file))
        })
        .await;
        assert!(std::str::from_utf8(&captured).unwrap().contains("content-type: application/json"));
        let body = json_request(&captured, "editEphemeralMessageText");
        assert_eq!(body["rich_message"]["media"][0]["media"]["media"], expected);
    }
}

#[tokio::test]
async fn game_score_public_requests_reject_negatives_without_connecting() {
    use std::io::ErrorKind;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let bot = Bot::new("123:test").set_api_url(url);
    let chat = ChatId(-1_001_234_567_890_123);
    let error = RequestValidationError::InvalidValue {
        path: RequestFieldPath::field("score"),
        reason: InvalidValueReason::MustBeInRange { min: 0, max: i32::MAX as usize },
    };
    for result in [
        bot.set_game_score(UserId(7), -1, chat, MessageId(13)).send().await.unwrap_err(),
        bot.set_game_score_inline(UserId(7), -1, "inline").send_ref().await.unwrap_err(),
    ] {
        assert!(matches!(result, RequestError::Validation(ref e) if e == &error), "{result:?}");
    }
    #[cfg(feature = "erased")]
    {
        let result = bot
            .clone()
            .erase()
            .set_game_score_inline(UserId(7), -1, "inline")
            .send()
            .await
            .unwrap_err();
        assert!(matches!(result, RequestError::Validation(ref e) if e == &error), "{result:?}");
    }
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}

#[tokio::test]
async fn game_score_requesters_keep_valid_boundaries_and_targets_on_the_wire() {
    for score in [0_i32, i32::MAX] {
        let chat = ChatId(-1_001_234_567_890_123);
        let normal = capture(|bot| bot.set_game_score(UserId(7), score, chat, MessageId(13))).await;
        assert_eq!(
            json_request(&normal, "setGameScore"),
            json!({"user_id": 7, "score": score, "chat_id": chat.0, "message_id": 13})
        );
        let inline = capture(|bot| bot.set_game_score_inline(UserId(7), score, "inline")).await;
        assert_eq!(
            json_request(&inline, "setGameScore"),
            json!({"user_id": 7, "score": score, "inline_message_id": "inline"})
        );
    }
}

#[path = "support/multipart.rs"]
mod raw_multipart;

fn captured_multipart_parts(request: &[u8], method: &str) -> Vec<(String, String, Vec<u8>)> {
    let end = request.windows(4).position(|bytes| bytes == b"\r\n\r\n").unwrap();
    let headers = std::str::from_utf8(&request[..end]).unwrap();
    let request_line = headers.lines().next().unwrap();
    let endpoint = match method {
        "EditMessageMediaInline" => "EditMessageMedia",
        _ => method,
    };
    assert!(
        request_line.to_ascii_lowercase().contains(&format!("/{} ", endpoint.to_ascii_lowercase())),
        "expected method {endpoint}, got {request_line}",
    );
    let boundary = headers
        .lines()
        .find_map(|line| {
            let (field, value) = line.split_once(':')?;
            field
                .eq_ignore_ascii_case("content-type")
                .then(|| value.split_once("boundary=").map(|(_, boundary)| boundary))
                .flatten()
        })
        .unwrap();
    raw_multipart::raw_parts(&request[end + 4..], boundary)
}

#[tokio::test]
async fn album_occurrences_round_trip_through_both_public_constructors_and_send_paths() {
    use std::collections::BTreeSet;

    use teloxide_core::requests::MultipartRequest;

    let source = InputFile::memory(&b"fixture"[..]);
    let cached = serde_json::to_value(&source).unwrap();
    let copy = |name| source.clone().file_name(name);
    let visual = vec![
        InputMediaPhoto::new(copy("photo")).into(),
        InputMediaLivePhoto::new(copy("live"), copy("live-photo")).into(),
        InputMediaVideo::new(copy("video"))
            .thumbnail(copy("video-thumb"))
            .cover(InputFile::memory(&b"cover"[..]).file_name("cover"))
            .into(),
    ];
    let audio = vec![
        InputMediaAudio::new(copy("audio")).thumbnail(copy("audio-thumb")).into(),
        InputMediaAudio::new(copy("audio-other")).into(),
    ];
    let documents = vec![
        InputMediaDocument::new(copy("document")).thumbnail(copy("doc-thumb")).into(),
        InputMediaDocument::new(copy("doc-other")).into(),
    ];
    let cases = [
        (
            visual,
            vec![
                (0, "media", "photo"),
                (1, "media", "live"),
                (1, "photo", "live-photo"),
                (2, "media", "video"),
                (2, "thumbnail", "video-thumb"),
                (2, "cover", "cover"),
            ],
        ),
        (
            audio,
            vec![
                (0, "media", "audio"),
                (0, "thumbnail", "audio-thumb"),
                (1, "media", "audio-other"),
            ],
        ),
        (
            documents,
            vec![
                (0, "media", "document"),
                (0, "thumbnail", "doc-thumb"),
                (1, "media", "doc-other"),
            ],
        ),
    ];
    for (items, expected) in cases {
        for manual in [false, true] {
            for borrowed in [false, true] {
                let wire = capture_inner(
                    |bot| {
                        if manual {
                            MultipartRequest::new(
                                bot,
                                SendMediaGroup::new(ChatId(7), items.clone()),
                            )
                        } else {
                            bot.send_media_group(ChatId(7), items.clone())
                        }
                    },
                    borrowed,
                )
                .await;
                let parts = captured_multipart_parts(&wire, "SendMediaGroup");
                let media: Value = serde_json::from_slice(
                    &parts.iter().find(|(key, _, _)| key == "media").unwrap().2,
                )
                .unwrap();
                let mut seen = BTreeSet::new();
                for &(index, slot, filename) in &expected {
                    let id =
                        media[index][slot].as_str().unwrap().strip_prefix("attach://").unwrap();
                    assert!(seen.insert(id), "{index}/{slot}: shared reference {id}");
                    let mut matches = parts.iter().filter(|(key, _, _)| key == id);
                    let (_, actual_name, bytes) = matches.next().unwrap();
                    assert_eq!(actual_name, filename);
                    assert_eq!(
                        bytes.as_slice(),
                        if filename == "cover" { &b"cover"[..] } else { &b"fixture"[..] }
                    );
                    assert!(matches.next().is_none());
                }
                assert_eq!(parts.len(), 2 + expected.len(), "no orphan file parts");
            }
        }
        let standalone = serde_json::to_value(&items).unwrap();
        assert_eq!(standalone[0]["media"], cached);
    }
}

#[tokio::test]
async fn custom_multipart_payload_uses_the_default_without_a_new_trait_method() {
    use teloxide_core::requests::{MultipartPayload, MultipartRequest};

    #[derive(serde::Serialize)]
    struct Custom {
        chat_id: ChatId,
        media: Vec<InputFile>,
    }

    impl Payload for Custom {
        type Output = bool;
        const NAME: &'static str = "SendMediaGroup";
    }

    impl MultipartPayload for Custom {
        fn copy_files(&self, visit: &mut dyn FnMut(InputFile)) {
            self.media.iter().cloned().for_each(visit);
        }

        fn move_files(&mut self, visit: &mut dyn FnMut(InputFile)) {
            self.media.drain(..).for_each(visit);
        }
    }

    let same = InputFile::memory(&b"custom fixture"[..]).file_name("first");
    let serialized = serde_json::to_value(&same).unwrap();
    let id = serialized.as_str().unwrap().strip_prefix("attach://").unwrap();
    for borrowed in [false, true] {
        let wire = capture_inner(
            |bot| {
                MultipartRequest::new(
                    bot,
                    Custom {
                        chat_id: ChatId(7),
                        media: vec![same.clone(), same.clone().file_name("second")],
                    },
                )
            },
            borrowed,
        )
        .await;
        let parts = captured_multipart_parts(&wire, "SendMediaGroup");
        let media: Value =
            serde_json::from_slice(&parts.iter().find(|(key, _, _)| key == "media").unwrap().2)
                .unwrap();
        assert_eq!(media, json!([serialized, serialized]));
        let mut files: Vec<_> = parts
            .iter()
            .filter(|(key, _, bytes)| key == id && bytes == b"custom fixture")
            .map(|(_, filename, _)| filename.as_str())
            .collect();
        files.sort_unstable();
        assert_eq!(files, ["first", "second"]);
    }
}

async fn check_rebound_multipart_slots<P>(
    build: impl Fn(Bot) -> teloxide_core::requests::MultipartRequest<P>,
    slots: &[(&str, Option<&str>, &str)],
) where
    P: Clone + teloxide_core::requests::MultipartPayload + serde::Serialize + 'static,
    P::Output: serde::de::DeserializeOwned,
{
    use std::collections::BTreeSet;

    use teloxide_core::requests::MultipartRequest;

    for manual in [false, true] {
        for borrowed in [false, true] {
            let wire = capture_inner(
                |bot| {
                    let request = build(bot.clone());
                    if manual {
                        MultipartRequest::new(bot, request.payload_ref().clone())
                    } else {
                        request
                    }
                },
                borrowed,
            )
            .await;
            let parts = captured_multipart_parts(&wire, P::NAME);
            let mut ids = BTreeSet::new();
            for &(part, pointer, filename) in slots {
                let bytes = &parts.iter().find(|(name, _, _)| name == part).unwrap().2;
                let reference = match pointer {
                    Some(pointer) => serde_json::from_slice::<Value>(bytes)
                        .unwrap()
                        .pointer(pointer)
                        .unwrap()
                        .as_str()
                        .unwrap()
                        .to_owned(),
                    None => std::str::from_utf8(bytes).unwrap().to_owned(),
                };
                let id = reference.strip_prefix("attach://").unwrap();
                assert!(ids.insert(id.to_owned()), "{}: duplicate reference", P::NAME);
                let mut matching = parts.iter().filter(|(name, _, _)| name == id);
                let (_, actual_name, bytes) = matching.next().unwrap();
                assert_eq!(actual_name, filename);
                assert_eq!(bytes, b"multipart fixture");
                assert!(matching.next().is_none(), "{}: duplicate MIME part", P::NAME);
            }
            assert_eq!(
                parts.iter().filter(|(_, filename, _)| !filename.is_empty()).count(),
                slots.len(),
                "{}: no extra upload parts",
                P::NAME
            );
        }
    }
}

#[tokio::test]
async fn common_multipart_carriers_rebind_every_typed_file_slot() {
    let source = InputFile::memory(&b"multipart fixture"[..]);
    let _ = serde_json::to_value(&source).unwrap();
    let file = |name| source.clone().file_name(name);
    let primary = |field| [(field, None, "main"), ("thumbnail", None, "thumb")];

    check_rebound_multipart_slots(
        |bot| bot.send_animation(file("main")).chat_id(ChatId(7)).thumbnail(file("thumb")),
        &primary("animation"),
    )
    .await;
    check_rebound_multipart_slots(
        |bot| bot.send_audio(file("main")).chat_id(ChatId(7)).thumbnail(file("thumb")),
        &primary("audio"),
    )
    .await;
    check_rebound_multipart_slots(
        |bot| bot.send_document(file("main")).chat_id(ChatId(7)).thumbnail(file("thumb")),
        &primary("document"),
    )
    .await;
    check_rebound_multipart_slots(
        |bot| bot.send_video_note(file("main")).chat_id(ChatId(7)).thumbnail(file("thumb")),
        &primary("video_note"),
    )
    .await;
    check_rebound_multipart_slots(
        |bot| {
            bot.send_video(file("main"))
                .chat_id(ChatId(7))
                .thumbnail(file("thumb"))
                .cover(file("cover"))
        },
        &[("video", None, "main"), ("thumbnail", None, "thumb"), ("cover", None, "cover")],
    )
    .await;
    check_rebound_multipart_slots(
        |bot| bot.send_live_photo(file("main"), file("photo")).chat_id(ChatId(7)),
        &[("live_photo", None, "main"), ("photo", None, "photo")],
    )
    .await;

    let edit = || {
        InputMedia::Video(
            InputMediaVideo::new(file("main")).thumbnail(file("thumb")).cover(file("cover")),
        )
    };
    let slots = [
        ("media", Some("/media"), "main"),
        ("media", Some("/thumbnail"), "thumb"),
        ("media", Some("/cover"), "cover"),
    ];
    check_rebound_multipart_slots(
        |bot| bot.edit_message_media(ChatId(7), MessageId(8), edit()),
        &slots,
    )
    .await;
    check_rebound_multipart_slots(
        |bot| bot.edit_message_media_inline("inline-fixture", edit()),
        &slots,
    )
    .await;
    check_rebound_multipart_slots(
        |bot| bot.edit_ephemeral_message_media(ChatId(7), UserId(7), 8, edit()),
        &slots,
    )
    .await;
    check_rebound_multipart_slots(
        |bot| {
            bot.send_paid_media(
                ChatId(7),
                1,
                [InputPaidMedia::Video(Box::new(
                    InputPaidMediaVideo::new(file("main"))
                        .thumbnail(file("thumb"))
                        .cover(file("cover")),
                ))],
            )
        },
        &[
            ("media", Some("/0/media"), "main"),
            ("media", Some("/0/thumbnail"), "thumb"),
            ("media", Some("/0/cover"), "cover"),
        ],
    )
    .await;

    let sticker = |name| InputSticker {
        sticker: file(name),
        format: StickerFormat::Static,
        emoji_list: vec!["🙂".into()],
        mask_position: None,
        keywords: Vec::new(),
    };
    check_rebound_multipart_slots(
        |bot| {
            bot.create_new_sticker_set(
                UserId(7),
                "example_by_fixture_bot",
                "Fixture",
                [sticker("a"), sticker("b")],
            )
        },
        &[("stickers", Some("/0/sticker"), "a"), ("stickers", Some("/1/sticker"), "b")],
    )
    .await;
}

#[tokio::test]
async fn poll_rebinds_description_explanation_and_option_uploads_together() {
    let source = InputFile::memory(&b"multipart fixture"[..]);
    let _ = serde_json::to_value(&source).unwrap();
    let file = |name| source.clone().file_name(name);

    check_rebound_multipart_slots(
        |bot| {
            bot.send_poll(
                ChatId(7),
                "Which fixture?",
                [
                    InputPollOption::new("Live photo").media(InputPollOptionMedia::LivePhoto(
                        InputMediaLivePhoto::new(file("option-motion"), file("option-still")),
                    )),
                    InputPollOption::new("Without media"),
                ],
            )
            .type_(PollType::Quiz)
            .correct_option_ids([0])
            .description("Description")
            .media(InputPollMedia::Video(
                InputMediaVideo::new(file("description-video"))
                    .thumbnail(file("description-thumb"))
                    .cover(file("description-cover")),
            ))
            .explanation("Explanation")
            .explanation_media(InputPollMedia::Photo(InputMediaPhoto::new(file("explanation"))))
        },
        &[
            ("media", Some("/media"), "description-video"),
            ("media", Some("/thumbnail"), "description-thumb"),
            ("media", Some("/cover"), "description-cover"),
            ("explanation_media", Some("/media"), "explanation"),
            ("options", Some("/0/media/media"), "option-motion"),
            ("options", Some("/0/media/photo"), "option-still"),
        ],
    )
    .await;
}

async fn check_rich_upload_names(edit: bool, borrowed: bool, warm: bool) {
    use teloxide_core::requests::MultipartRequest;
    let file = InputFile::memory(&b"multipart fixture"[..]);
    if warm {
        // A consumer may already have serialized the source for diagnostics.
        let _ = serde_json::to_value(&file).unwrap();
    }
    let rich = InputRichMessage::blocks(["left.bin", "right.bin"].map(|name| {
        InputRichBlock::Document(InputRichBlockDocument {
            document: InputMediaDocument::new(file.clone().file_name(name)),
            caption: None,
        })
    }));
    let (method, wire) = if edit {
        (
            "EditMessageText",
            capture_inner(
                |bot| {
                    MultipartRequest::new(bot, EditMessageText::rich(ChatId(7), MessageId(3), rich))
                },
                borrowed,
            )
            .await,
        )
    } else {
        (
            "SendRichMessage",
            capture_inner(|bot| bot.send_rich_message(rich).chat_id(ChatId(7)), borrowed).await,
        )
    };
    let parts = captured_multipart_parts(&wire, method);
    let rich: Value =
        serde_json::from_slice(&parts.iter().find(|p| p.0 == "rich_message").unwrap().2).unwrap();
    let attachments = parts.iter().filter(|p| !p.1.is_empty()).collect::<Vec<_>>();
    assert_eq!(attachments.len(), 2);
    for (index, filename) in ["left.bin", "right.bin"].into_iter().enumerate() {
        let id = rich["blocks"][index]["document"]["media"]
            .as_str()
            .unwrap()
            .strip_prefix("attach://")
            .unwrap();
        let matches = attachments
            .iter()
            .filter(|p| p.0 == id)
            .map(|p| (&*p.1, p.2.as_slice()))
            .collect::<Vec<_>>();
        assert_eq!(
            matches,
            [(filename, b"multipart fixture".as_slice())],
            "{method}, borrowed={borrowed}, warm={warm}"
        );
    }
}

#[tokio::test]
async fn rich_document_cold_clones_keep_distinct_filenames() {
    for edit in [false, true] {
        for borrowed in [false, true] {
            check_rich_upload_names(edit, borrowed, false).await;
        }
    }
}

#[tokio::test]
async fn rich_send_owned_rebinds_serialized_clones() {
    check_rich_upload_names(false, false, true).await;
}

#[tokio::test]
async fn rich_send_borrowed_rebinds_serialized_clones() {
    check_rich_upload_names(false, true, true).await;
}

#[tokio::test]
async fn rich_edit_owned_rebinds_serialized_clones() {
    check_rich_upload_names(true, false, true).await;
}

#[tokio::test]
async fn rich_edit_borrowed_rebinds_serialized_clones() {
    check_rich_upload_names(true, true, true).await;
}
