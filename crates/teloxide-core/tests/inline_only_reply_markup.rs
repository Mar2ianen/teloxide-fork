use serde_json::{json, to_value};
use teloxide_core::{payloads::*, types::*};

#[test]
fn inline_only_methods_serialize_the_same_inline_keyboard() {
    let markup = InlineKeyboardMarkup::new([[InlineKeyboardButton::callback("Test", "test")]]);
    let chat = ChatId(1);
    let id = MessageId(2);
    let business = BusinessConnectionId("test".into());
    let checklist = || InputChecklist {
        title: "Test".into(),
        parse_mode: None,
        title_entities: None,
        tasks: vec![InputChecklistTask {
            id: ChecklistTaskId(1),
            text: "Task".into(),
            parse_mode: None,
            text_entities: None,
        }],
        others_can_add_tasks: false,
        others_can_mark_tasks_as_done: false,
    };

    let expected = json!({"inline_keyboard": [[{"text": "Test", "callback_data": "test"}]]});
    assert_eq!(to_value(ReplyMarkup::from(markup.clone())).unwrap(), expected);
    for payload in [
        to_value(
            SendChecklist::new(business.clone(), chat, checklist()).reply_markup(markup.clone()),
        ),
        to_value(
            EditMessageChecklist::new(business, chat, id, checklist()).reply_markup(markup.clone()),
        ),
        to_value(SendGame::new(chat, "test").reply_markup(markup.clone())),
        to_value(EditMessageLiveLocation::new(chat, id, 1.0, 2.0).reply_markup(markup.clone())),
        to_value(
            EditMessageLiveLocationInline::new("inline", 1.0, 2.0).reply_markup(markup.clone()),
        ),
        to_value(StopMessageLiveLocation::new(chat, id).reply_markup(markup.clone())),
        to_value(StopMessageLiveLocationInline::new("inline").reply_markup(markup)),
    ] {
        assert_eq!(payload.unwrap()["reply_markup"], expected);
    }
}

#[test]
fn send_message_still_accepts_reply_keyboard_removal() {
    let payload =
        SendMessage::new("test").chat_id(ChatId(1)).reply_markup(ReplyMarkup::kb_remove());
    assert_eq!(to_value(payload).unwrap()["reply_markup"], json!({"remove_keyboard": true}));
}
