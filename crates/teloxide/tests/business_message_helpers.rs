use serde::Serialize;
use serde_json::{json, Value};
use telorite::{
    prelude::*,
    requests::HasPayload,
    sugar::bot::BotMessagesExt,
    types::{InputFile, InputMedia, InputMediaPhoto, MessageId, MessageKind, ParseMode},
};

fn wire<P: Serialize + telorite::requests::Payload>(
    request: impl HasPayload<Payload = P>,
) -> Value {
    serde_json::to_value(request.payload_ref()).unwrap()
}

#[test]
fn message_helpers_preserve_business_target_only_where_the_wire_supports_it() {
    let bot = Bot::new("TOKEN");
    let chat = ChatId(42);
    let id = MessageId(17);
    let destination = ChatId(83);
    let media = || InputMedia::Photo(InputMediaPhoto::new(InputFile::file_id("photo".into())));

    for (connection, unknown) in
        [(None, false), (Some("business:42"), false), (Some("business:43"), true)]
    {
        let mut fixture = json!({
            "message_id": id.0,
            "date": 1,
            "chat": {"id": chat.0, "type": "private"}
        });
        if unknown {
            fixture["future_message_content"] = json!({"title": "test"});
        } else {
            fixture["text"] = json!("original");
        }
        if let Some(connection) = connection {
            fixture["business_connection_id"] = json!(connection);
        }
        let message: Message = serde_json::from_value(fixture).unwrap();
        assert_eq!(matches!(message.kind, MessageKind::Unknown(_)), unknown);
        assert_eq!(message.business_connection_id().map(|id| id.0.as_str()), connection);

        macro_rules! equivalent {
            ($business:expr; $($helper:expr => $direct:expr),+ $(,)?) => {$(
                let mut expected = wire($direct);
                if let Some(connection) = $business {
                    expected["business_connection_id"] = json!(connection);
                }
                assert_eq!(wire($helper), expected, "{}", stringify!($helper));
            )+};
        }

        equivalent!(
            connection;
            bot.edit_live_location(&message, 59.9, 30.3) => bot.edit_message_live_location(chat, id, 59.9, 30.3),
            bot.stop_live_location(&message) => bot.stop_message_live_location(chat, id),
            bot.pin(&message).disable_notification(true) => bot.pin_chat_message(chat, id).disable_notification(true),
            bot.unpin(&message) => bot.unpin_chat_message(chat).message_id(id),
            bot.edit_text(&message, "new").parse_mode(ParseMode::Html) => bot.edit_message_text(chat, id, "new").parse_mode(ParseMode::Html),
            bot.edit_caption(&message).caption("caption") => bot.edit_message_caption(chat, id).caption("caption"),
            bot.edit_media(&message, media()) => bot.edit_message_media(chat, id, media()),
            bot.edit_reply_markup(&message) => bot.edit_message_reply_markup(chat, id),
            bot.stop_poll_message(&message) => bot.stop_poll(chat, id),
        );

        equivalent!(
            None::<&str>;
            bot.forward(destination, &message) => bot.forward_message(destination, chat, id),
            bot.copy(destination, &message) => bot.copy_message(destination, chat, id),
            bot.set_reaction(&message) => bot.set_message_reaction(chat, id),
            bot.delete(&message) => bot.delete_message(chat, id),
        );
    }
}
