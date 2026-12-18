// SPDX-License-Identifier: MIT

//! The frozen IR intentionally leaves many numeric ID ranges implicit. Check
//! the generated public types so narrowing both the generator and its checked-
//! in output together cannot evade parity or the generic min/max mutation gate.

use std::{fs, path::Path};

use serde_json::Value;

const IR: &str = include_str!("../src/codegen/bot_api_ir.json");

#[derive(Debug)]
struct Slot {
    method: String,
    argument: String,
    payload: String,
    field: String,
    public_type: &'static str,
}

fn payload_file(method: &str) -> String {
    let mut name = String::new();
    for letter in method.chars() {
        if letter.is_ascii_uppercase() {
            if !name.is_empty() {
                name.push('_');
            }
            name.push(letter.to_ascii_lowercase());
        } else {
            name.push(letter);
        }
    }
    name
}

fn has_name(argument: &str, suffix: &str) -> bool {
    argument == suffix || argument.strip_suffix(suffix).is_some_and(|p| p.ends_with('_'))
}

fn expected_slots() -> Vec<Slot> {
    let ir: Value = serde_json::from_str(IR).unwrap();
    let mut slots = Vec::new();
    for method in ir["methods"].as_array().unwrap() {
        let name = method["name"].as_str().unwrap();
        for arg in method["args"].as_array().unwrap() {
            let argument = arg["name"].as_str().unwrap();
            let ty = &arg["type"];
            let repr = ty["kind"].as_str().unwrap();
            let mut payload = payload_file(name);
            let mut field = argument;
            let public_type = if has_name(argument, "user_id") {
                assert_eq!(repr, "integer", "{name}.{argument}");
                "UserId"
            } else if has_name(argument, "user_ids") {
                assert_eq!(repr, "array", "{name}.{argument}");
                assert_eq!(ty["items"]["kind"], "integer", "{name}.{argument}");
                "Vec<UserId>"
            } else if has_name(argument, "chat_id") {
                match (name, argument, repr) {
                    // These methods' signed chat component is inside the
                    // TargetMessage enum or in a distinct generated payload.
                    ("getGameHighScores", "chat_id", "integer") => {
                        field = "target";
                        "TargetMessage"
                    }
                    ("sendGift", "chat_id", "or") => {
                        payload = "send_gift_chat".to_owned();
                        "Recipient"
                    }
                    // Private-user-only drafts use the full unsigned user ID.
                    ("sendMessageDraft" | "sendRichMessageDraft", "chat_id", "integer") => "UserId",
                    // Checklist's pinned conversion requires numeric IDs;
                    // sendGame retains its existing signed numeric API.
                    ("sendChecklist" | "editMessageChecklist" | "sendGame", "chat_id", "or") => {
                        "ChatId"
                    }
                    (_, _, "integer") => "ChatId",
                    (_, _, "or") => {
                        let kinds: Vec<_> = ty["items"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|part| part["kind"].as_str().unwrap())
                            .collect();
                        assert!(
                            kinds.len() == 2
                                && kinds.contains(&"integer")
                                && kinds.contains(&"string"),
                            "{name}.{argument}: unknown chat union {kinds:?}"
                        );
                        "Recipient"
                    }
                    _ => {
                        panic!("{name}.{argument}: unaudited chat identifier representation {repr}")
                    }
                }
            } else if has_name(argument, "chat_ids") {
                assert_eq!(repr, "array", "{name}.{argument}");
                assert_eq!(ty["items"]["kind"], "integer", "{name}.{argument}");
                "Vec<ChatId>"
            } else {
                continue;
            };
            slots.push(Slot {
                method: name.to_owned(),
                argument: argument.to_owned(),
                payload,
                field: field.to_owned(),
                public_type,
            });
        }
    }
    assert!(slots.iter().any(|slot| slot.public_type == "ChatId"));
    assert!(slots.iter().any(|slot| slot.public_type == "UserId"));
    slots
}

fn generated_field_type<'a>(source: &'a str, field: &str) -> Option<&'a str> {
    let prefix = format!("pub {field}: ");
    let mut fields = source
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix(&prefix)?.split([' ', ',']).next());
    let field_type = fields.next()?;
    assert!(fields.next().is_none(), "multiple generated declarations of {field}");
    Some(field_type)
}

fn check_slots(slots: &[Slot], read: impl Fn(&str) -> String) -> Vec<String> {
    slots
        .iter()
        .filter_map(|slot| {
            let text = read(&slot.payload);
            let actual = generated_field_type(&text, &slot.field);
            (actual != Some(slot.public_type)).then(|| {
                format!(
                    "{}.{} ({}.{}): expected {}, got {}",
                    slot.method,
                    slot.argument,
                    slot.payload,
                    slot.field,
                    slot.public_type,
                    actual.unwrap_or("<missing>"),
                )
            })
        })
        .collect()
}

fn generated_payload(name: &str) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/payloads");
    fs::read_to_string(dir.join(format!("{name}.rs"))).unwrap()
}

#[test]
fn frozen_method_chat_user_id_domains_match_generated_payloads() {
    // Following the two carriers is required for transformed/default target
    // arguments; checking nominal names without their numeric leaves isn't enough.
    for (source, declaration) in [
        (include_str!("../src/types/chat_id.rs"), "pub struct ChatId(pub i64);"),
        (include_str!("../src/types/user_id.rs"), "pub struct UserId(pub u64);"),
        (include_str!("../src/types/recipient.rs"), "Id(ChatId),"),
        (include_str!("../src/types/target_message.rs"), "chat_id: Recipient,"),
    ] {
        assert!(source.lines().any(|line| line.trim() == declaration), "missing {declaration}");
    }
    let errors = check_slots(&expected_slots(), generated_payload);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn frozen_method_chat_user_id_guard_rejects_narrowing_but_not_other_integers() {
    let slots = expected_slots();
    for (antecedent, mutant, expected) in [
        ("pub chat_id: ChatId", "pub chat_id: u32", Some("chat_id")),
        ("pub user_id: UserId", "pub user_id: u32", Some("user_id")),
        ("pub score: i32", "pub score: u16", None),
    ] {
        let errors = check_slots(&slots, |name| {
            let source = generated_payload(name);
            if name == "set_game_score" {
                assert_eq!(source.matches(antecedent).count(), 1);
                source.replacen(antecedent, mutant, 1)
            } else {
                source
            }
        });
        if let Some(argument) = expected {
            assert_eq!(errors.len(), 1, "{errors:?}");
            assert!(errors[0].starts_with(&format!("setGameScore.{argument}")), "{errors:?}");
            assert!(errors[0].ends_with("got u32"), "{errors:?}");
        } else {
            assert!(errors.is_empty(), "named ID gate checked unrelated numeric field: {errors:?}");
        }
    }
}
