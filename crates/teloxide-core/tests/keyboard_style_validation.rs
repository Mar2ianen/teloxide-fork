use teloxide_core::{
    payloads::{SendMessage, SendMessageSetters},
    requests::{InvalidValueReason, Payload, RequestValidationError},
    types::{InlineKeyboardButton, KeyboardButton, ReplyMarkup},
};

fn payload(markup: ReplyMarkup) -> SendMessage {
    SendMessage::new("text").chat_id(teloxide_core::types::ChatId(1)).reply_markup(markup)
}

fn button(style: &str) -> KeyboardButton {
    let mut button = KeyboardButton::new("styled");
    button.style = Some(style.to_owned());
    button
}

#[test]
fn outgoing_keyboards_preserve_supported_styles_and_absence() {
    let ordinary = payload(ReplyMarkup::keyboard([[
        button("danger"),
        button("success"),
        button("primary"),
        KeyboardButton::new("plain"),
    ]]));
    let inline = payload(ReplyMarkup::inline_kb([[
        InlineKeyboardButton::callback("danger", "one").style("danger"),
        InlineKeyboardButton::callback("success", "two").style("success"),
        InlineKeyboardButton::callback("primary", "three").style("primary"),
        InlineKeyboardButton::callback("plain", "four"),
    ]]));

    for (payload, layout) in [(ordinary, "keyboard"), (inline, "inline_keyboard")] {
        let before = serde_json::to_value(&payload).unwrap();
        assert!(Payload::validate(&payload).is_ok());
        let after = serde_json::to_value(&payload).unwrap();
        assert_eq!(before, after);
        let row = after["reply_markup"][layout][0].as_array().unwrap();
        assert_eq!(row[0]["style"], "danger");
        assert_eq!(row[1]["style"], "success");
        assert_eq!(row[2]["style"], "primary");
        assert_eq!(row[3]["text"], "plain");
        assert!(row[3].get("style").is_none());
    }
}

#[test]
fn outgoing_styles_report_the_correct_button_path() {
    let ordinary = payload(ReplyMarkup::keyboard([
        [button("danger"), KeyboardButton::new("plain")],
        [button("success"), button("link")],
    ]));
    let inline = payload(ReplyMarkup::inline_kb([
        [
            InlineKeyboardButton::callback("danger", "one").style("danger"),
            InlineKeyboardButton::callback("plain", "two"),
        ],
        [
            InlineKeyboardButton::callback("success", "three").style("success"),
            InlineKeyboardButton::callback("link", "four").style("link"),
        ],
    ]));

    for (payload, expected, allowed) in [
        (
            ordinary,
            "reply_markup.keyboard[1][1].style",
            &["danger", "success", "primary", "default", ""][..],
        ),
        (inline, "reply_markup[1][1].style", &["danger", "success", "primary", "default", ""][..]),
    ] {
        let before = serde_json::to_value(&payload).unwrap();
        let Err(RequestValidationError::InvalidValue {
            path,
            reason: InvalidValueReason::MustBeOneOf(styles),
        }) = Payload::validate(&payload)
        else {
            panic!("native keyboards must reject link styling before dispatch");
        };
        assert_eq!(path.to_string(), expected);
        assert_eq!(styles, allowed);
        assert_eq!(serde_json::to_value(&payload).unwrap(), before);
    }
}

#[test]
fn native_reply_styles_report_the_first_invalid_button_in_row_major_order() {
    let invalid = [(1, 1, "link"), (1, 2, "future_style"), (2, 0, " default")];
    for start in 0..invalid.len() {
        let mut rows = [
            [button("danger"), KeyboardButton::new("plain"), button("success")],
            [button("PRIMARY"), button("default"), button("")],
            [button("primary"), KeyboardButton::new("plain"), button("danger")],
        ];
        for &(row, column, style) in &invalid[start..] {
            rows[row][column] = button(style);
        }
        let payload = payload(ReplyMarkup::keyboard(rows));
        let Err(RequestValidationError::InvalidValue {
            path,
            reason: InvalidValueReason::MustBeOneOf(styles),
        }) = Payload::validate(&payload)
        else {
            panic!("expected invalid style with a precise reply keyboard path");
        };
        let (row, column, _) = invalid[start];
        assert_eq!(path.to_string(), format!("reply_markup.keyboard[{row}][{column}].style"));
        assert_eq!(styles, &["danger", "success", "primary", "default", ""]);
    }
}

#[test]
fn compatibility_spellings_remain_exact_for_both_layouts() {
    for style in ["", "default", "DeFaUlT", "DANGER", "SuCcEsS", "PRIMARY"] {
        let reply = payload(ReplyMarkup::keyboard([[button(style)]]));
        assert!(Payload::validate(&reply).is_ok(), "{style:?}");
        assert_eq!(
            serde_json::to_value(reply).unwrap()["reply_markup"]["keyboard"][0][0]["style"],
            style
        );

        let inline =
            payload(ReplyMarkup::inline_kb([[
                InlineKeyboardButton::callback("styled", "one").style(style)
            ]]));
        assert!(Payload::validate(&inline).is_ok(), "inline {style:?}");
        assert_eq!(
            serde_json::to_value(inline).unwrap()["reply_markup"]["inline_keyboard"][0][0]["style"],
            style
        );
    }
    for style in ["LINK", "future_style", " primary", "default "] {
        let reply = payload(ReplyMarkup::keyboard([[button(style)]]));
        assert!(
            matches!(
                Payload::validate(&reply),
                Err(RequestValidationError::InvalidValue { path, .. })
                    if path.to_string() == "reply_markup.keyboard[0][0].style"
            ),
            "reply {style:?}"
        );
        let inline =
            payload(ReplyMarkup::inline_kb([[
                InlineKeyboardButton::callback("styled", "one").style(style)
            ]]));
        assert!(
            matches!(
                Payload::validate(&inline),
                Err(RequestValidationError::InvalidValue { path, .. })
                    if path.to_string() == "reply_markup[0][0].style"
            ),
            "inline {style:?}"
        );
    }
}

#[test]
fn incoming_unknown_styles_remain_open_strings() {
    for wire in [
        r#"{"keyboard":[[{"text":"button","style":"future_style"}]]}"#,
        r#"{"inline_keyboard":[[{"text":"button","style":"future_style","callback_data":"one"}]]}"#,
    ] {
        let decoded: ReplyMarkup = serde_json::from_str(wire).unwrap();
        let style = match &decoded {
            ReplyMarkup::Keyboard(markup) => &markup.keyboard[0][0].style,
            ReplyMarkup::InlineKeyboard(markup) => &markup.inline_keyboard[0][0].style,
            ReplyMarkup::KeyboardRemove(_) | ReplyMarkup::ForceReply(_) => {
                panic!("missing keyboard")
            }
        };
        assert_eq!(style.as_deref(), Some("future_style"));
        assert_eq!(
            serde_json::to_value(decoded).unwrap(),
            serde_json::from_str::<serde_json::Value>(wire).unwrap()
        );
    }
}

#[test]
fn reply_markup_without_buttons_is_unaffected() {
    for (markup, key) in
        [(ReplyMarkup::force_reply(), "force_reply"), (ReplyMarkup::kb_remove(), "remove_keyboard")]
    {
        let payload = payload(markup);
        assert!(Payload::validate(&payload).is_ok());
        let serialized = serde_json::to_value(payload).unwrap();
        assert_eq!(serialized["reply_markup"][key], true);
    }
    let payload = SendMessage::new("text").chat_id(teloxide_core::types::ChatId(1));
    assert!(Payload::validate(&payload).is_ok());
    assert!(serde_json::to_value(payload).unwrap().get("reply_markup").is_none());
}

#[test]
fn native_keyboard_styles_cover_every_ascii_case_spelling() {
    // The pinned Bot API server ASCII-lowercases the string before matching,
    // for both ordinary layouts.
    for word in ["danger", "success", "primary", "default", ""] {
        for mask in 0..(1 << word.len()) {
            let style: String = word
                .bytes()
                .enumerate()
                .map(|(index, byte)| {
                    let uppercase = mask & (1 << index) != 0;
                    char::from(if uppercase { byte.to_ascii_uppercase() } else { byte })
                })
                .collect();
            let reply = payload(ReplyMarkup::keyboard([[button(&style)]]));
            assert!(Payload::validate(&reply).is_ok(), "reply {style:?}");
            assert_eq!(
                serde_json::to_value(reply).unwrap()["reply_markup"]["keyboard"][0][0]["style"],
                style
            );

            let inline = payload(ReplyMarkup::inline_kb([[InlineKeyboardButton::callback(
                "styled", "one",
            )
            .style(style.clone())]]));
            assert!(Payload::validate(&inline).is_ok(), "inline {style:?}");
            assert_eq!(
                serde_json::to_value(inline).unwrap()["reply_markup"]["inline_keyboard"][0][0]
                    ["style"],
                style
            );
        }
    }

    for style in ["danger\0", "danger\n", " danger", "défault", "ＳＵＣＣＥＳＳ"] {
        let reply = payload(ReplyMarkup::keyboard([[button(style)]]));
        assert!(Payload::validate(&reply).is_err(), "reply {style:?}");
        let inline =
            payload(ReplyMarkup::inline_kb([[
                InlineKeyboardButton::callback("styled", "one").style(style)
            ]]));
        assert!(Payload::validate(&inline).is_err(), "inline {style:?}");
    }
}

#[test]
fn request_users_max_quantity_is_validated_on_outbound_only() {
    use teloxide_core::types::{ButtonRequest, KeyboardButtonRequestUsers, RequestId};

    fn request_users_button(max_quantity: u8) -> KeyboardButton {
        let mut request_users = KeyboardButtonRequestUsers::new(RequestId(1));
        request_users.max_quantity = max_quantity;
        let mut button = KeyboardButton::new("styled");
        button.request = Some(Box::new(ButtonRequest::RequestUsers(request_users)));
        button
    }

    // Omitted quantity defaults to 1 and stays off the wire.
    let defaulted = payload(ReplyMarkup::keyboard([[request_users_button(1)]]));
    assert!(Payload::validate(&defaulted).is_ok());
    let serialized = serde_json::to_value(&defaulted).unwrap();
    assert!(serialized["reply_markup"]["keyboard"][0][0]["request_users"]["max_quantity"].is_null());

    for quantity in [1_u8, 10] {
        let payload = payload(ReplyMarkup::keyboard([[request_users_button(quantity)]]));
        assert!(Payload::validate(&payload).is_ok(), "{quantity}");
    }

    for quantity in [0_u8, 11, 255] {
        let payload = payload(ReplyMarkup::keyboard([[request_users_button(quantity)]]));
        let Err(RequestValidationError::InvalidValue {
            path,
            reason: InvalidValueReason::MustBeInRange { min, max },
        }) = Payload::validate(&payload)
        else {
            panic!("quantity {quantity} must be rejected on outbound validation");
        };
        assert_eq!(path.to_string(), "reply_markup.keyboard[0][0].request_users.max_quantity");
        assert_eq!((min, max), (1, 10));
    }

    // Incoming wire values outside the range still decode (open input); the
    // outbound validator is where the contract is enforced.
    let decoded: KeyboardButtonRequestUsers =
        serde_json::from_str(r#"{"request_id":1,"max_quantity":255}"#).unwrap();
    assert_eq!(decoded.max_quantity, 255);
}
