use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use super::*;
use crate::types::{CallbackQuery, Update, UpdateKind};

fn limit(depth: usize) -> NonZeroUsize {
    NonZeroUsize::new(depth).unwrap()
}

fn message(body: Value) -> Value {
    let mut wire = json!({
        "message_id": 1,
        "date": 1,
        "chat": {"id": 1, "type": "private", "first_name": "Test"},
    });
    wire.as_object_mut().unwrap().extend(body.as_object().unwrap().clone());
    wire
}

fn plain() -> Value {
    message(json!({"text": "ok"}))
}

fn reply(child: Value) -> Value {
    message(json!({"text": "reply", "reply_to_message": child}))
}

fn chain() -> Value {
    reply(reply(plain()))
}

fn callback(child: Value) -> Value {
    json!({
        "id": "callback",
        "from": {"id": 2, "is_bot": false, "first_name": "Tester"},
        "chat_instance": "chat",
        "data": "ok",
        "message": child,
    })
}

fn as_text<T: DeserializeOwned>(value: &Value) -> serde_json::Result<T> {
    serde_json::from_str(&value.to_string())
}

fn depth_result<T, E>(decode: impl FnOnce() -> Result<T, E>) -> Result<T, DecodeFailure<E>> {
    capture_depth_error(decode)
}

fn assert_depth<T, E>(outcome: Result<T, DecodeFailure<E>>, expected: usize) {
    assert!(
        matches!(outcome, Err(DecodeFailure::Depth(error)) if error.limit() == limit(expected)),
        "expected typed depth outcome for {expected}"
    );
}

#[test]
fn every_typed_message_edge_counts_even_through_service_wrappers() {
    let child = plain();
    let cases = [
        json!({"text":"reply","reply_to_message": child}),
        json!({"future_field": true,"reply_to_message": child}),
        json!({"pinned_message": child}),
        json!({"giveaway_completed":{"winner_count":0,"giveaway_message":child}}),
        json!({"checklist_tasks_done":{"checklist_message":child}}),
        json!({"checklist_tasks_added":{"checklist_message":child,"tasks":[]}}),
        json!({"suggested_post_approved":{"suggested_post_message":child,"send_date":1}}),
        json!({"suggested_post_approval_failed":{"suggested_post_message":child,"price":{"currency":"XTR","amount":5}}}),
        json!({"suggested_post_declined":{"suggested_post_message":child}}),
        json!({"suggested_post_paid":{"suggested_post_message":child,"currency":"XTR"}}),
        json!({"suggested_post_refunded":{"suggested_post_message":child,"reason":"post_deleted"}}),
        json!({"poll_option_added":{"poll_message":child,"option_persistent_id":"p","option_text":"yes"}}),
        json!({"poll_option_deleted":{"poll_message":child,"option_persistent_id":"p","option_text":"yes"}}),
    ];

    for body in cases {
        let wire = message(body);
        with_test_limit(limit(2), || {
            let text = as_text::<Message>(&wire).unwrap();
            let owned = serde_json::from_value::<Message>(wire.clone()).unwrap();
            assert_eq!(text, owned);
            assert_eq!(text.clone(), text);
        });
        with_test_limit(limit(1), || {
            assert_depth(depth_result(|| as_text::<Message>(&wire)), 1);
            assert_depth(depth_result(|| serde_json::from_value::<Message>(wire.clone())), 1);
        });
    }
}

#[test]
fn envelopes_do_not_charge_nodes_and_walks_reset_between_records() {
    let chain = chain();
    let direct_callback = callback(chain.clone());
    let kind = json!({"callback_query":direct_callback});
    let update = json!({"update_id":9,"callback_query":direct_callback});

    with_test_limit(limit(3), || {
        assert!(as_text::<Message>(&chain).is_ok());
        assert!(as_text::<MaybeInaccessibleMessage>(&chain).is_ok());
        assert!(as_text::<CallbackQuery>(&direct_callback).is_ok());
        assert!(as_text::<UpdateKind>(&kind).is_ok());
        assert!(as_text::<Update>(&update).is_ok());
        assert_eq!(serde_json::from_value::<Vec<Message>>(json!([chain, chain])).unwrap().len(), 2);
    });
    with_test_limit(limit(2), || {
        assert_depth(depth_result(|| as_text::<Message>(&chain)), 2);
        assert_depth(depth_result(|| as_text::<MaybeInaccessibleMessage>(&chain)), 2);
        assert_depth(depth_result(|| as_text::<CallbackQuery>(&direct_callback)), 2);
        assert_depth(depth_result(|| as_text::<UpdateKind>(&kind)), 2);

        for kind in [
            "message",
            "edited_message",
            "channel_post",
            "edited_channel_post",
            "guest_message",
            "business_message",
            "edited_business_message",
        ] {
            let update = json!({"update_id":5,(kind):chain});
            assert_depth(depth_result(|| as_text::<Update>(&update)), 2);
            assert_depth(depth_result(|| serde_json::from_value::<Update>(update.clone())), 2);
            let malformed = json!({"update_id":5,(kind):{"date":"bad"}});
            let unknown = json!({"update_id":6,"future_update":{"opaque":chain}});
            let ambiguous = json!({"update_id":7,(kind):chain,"poll":{"unparsed":true}});
            for wire in [malformed, unknown, ambiguous] {
                assert!(matches!(as_text::<Update>(&wire).unwrap().kind, UpdateKind::Error(_)));
                let mut raw = wire.as_object().unwrap().clone();
                raw.remove("update_id");
                assert!(matches!(
                    serde_json::from_value::<UpdateKind>(Value::Object(raw)).unwrap(),
                    UpdateKind::Error(_)
                ));
            }
            let valid = json!({"update_id":8,(kind):plain()});
            assert!(!matches!(as_text::<Update>(&valid).unwrap().kind, UpdateKind::Error(_)));
        }
        assert_depth(depth_result(|| as_text::<Update>(&update)), 2);
        assert!(as_text::<Message>(&plain()).is_ok());
        let opaque = message(json!({"future_content":{"message":chain}}));
        assert!(matches!(as_text::<Message>(&opaque).unwrap().kind(), MessageKind::Unknown(_)));
    });
}

#[test]
fn date_zero_is_a_zero_cost_leaf_in_all_maybe_edges() {
    let mut zero = message(json!({}));
    zero["date"] = json!(0);
    let mut bad_zero = zero.clone();
    bad_zero["date"] = json!("0");
    with_test_limit(limit(1), || {
        for body in [
            json!({"pinned_message":zero}),
            json!({"poll_option_added":{"poll_message":zero,"option_persistent_id":"p","option_text":"yes"}}),
            json!({"poll_option_deleted":{"poll_message":zero,"option_persistent_id":"p","option_text":"yes"}}),
        ] {
            assert!(serde_json::from_value::<Message>(message(body)).is_ok());
        }
        let at_boundary = serde_json::from_value::<CallbackQuery>(callback(zero.clone())).unwrap();
        assert!(matches!(at_boundary.message, Some(MaybeInaccessibleMessage::Inaccessible(_))));
        assert!(matches!(
            as_text::<MaybeInaccessibleMessage>(&zero).unwrap(),
            MaybeInaccessibleMessage::Inaccessible(_)
        ));
        assert!(as_text::<MaybeInaccessibleMessage>(&bad_zero).is_err());
    });
    // A direct Message with date=0 is still a typed Message. Only the Maybe
    // wrapper can choose the inaccessible leaf.
    with_test_limit(limit(1), || {
        assert_depth(depth_result(|| as_text::<Message>(&reply(zero))), 1);
    });
}

#[test]
fn cbor_uses_the_same_typed_message_meter() {
    let typed = as_text::<Message>(&chain()).unwrap();
    let mut cbor = Vec::new();
    ciborium::into_writer(&typed, &mut cbor).unwrap();
    with_test_limit(limit(3), || {
        assert_eq!(ciborium::from_reader::<Message, _>(cbor.as_slice()).unwrap(), typed);
    });
    with_test_limit(limit(2), || {
        assert_depth(depth_result(|| ciborium::from_reader::<Message, _>(cbor.as_slice())), 2);
    });
}

#[test]
fn nested_capture_is_scoped_and_success_discards_its_side_channel() {
    with_test_limit(limit(1), || {
        let over = reply(plain());
        assert!(matches!(
            depth_result(|| {
                assert_depth(depth_result(|| as_text::<Message>(&over)), 1);
                Err::<(), _>("outer ordinary error")
            }),
            Err(DecodeFailure::Other("outer ordinary error"))
        ));
        assert!(matches!(
            depth_result(|| {
                let _: Result<Message, DecodeFailure<_>> = depth_result(|| as_text(&over));
                Ok::<_, ()>(())
            }),
            Ok(())
        ));
        assert!(matches!(
            depth_result(|| Err::<(), _>("ordinary")),
            Err(DecodeFailure::Other("ordinary"))
        ));
        assert!(as_text::<Message>(&plain()).is_ok());
    });
}

#[test]
fn directly_decoded_service_and_full_chat_envelopes_start_at_their_message() {
    use crate::types::{
        ChatFullInfo, ChecklistTasksAdded, ChecklistTasksDone, GiveawayCompleted, PollOptionAdded,
        PollOptionDeleted, SuggestedPostApprovalFailed, SuggestedPostApproved,
        SuggestedPostDeclined, SuggestedPostPaid, SuggestedPostRefunded,
    };

    let chain = chain();
    macro_rules! check {
        ($ty:ty, $wire:expr) => {{
            let wire = $wire;
            with_test_limit(limit(3), || assert!(as_text::<$ty>(&wire).is_ok(), "{wire}"));
            with_test_limit(limit(2), || {
                assert_depth(depth_result(|| as_text::<$ty>(&wire)), 2);
                assert_depth(depth_result(|| serde_json::from_value::<$ty>(wire.clone())), 2);
            });
        }};
    }

    check!(
        ChatFullInfo,
        json!({
            "id":42,"type":"private","first_name":"Example","accent_color_id":0,
            "max_reaction_count":1,
            "accepted_gift_types":{
                "unlimited_gifts":false, "limited_gifts":false, "unique_gifts":false,
                "premium_subscription":false,"gifts_from_channels":false,
            },
            "pinned_message":chain,
        })
    );
    check!(GiveawayCompleted, json!({"winner_count":0,"giveaway_message":chain}));
    check!(ChecklistTasksDone, json!({"checklist_message":chain}));
    check!(ChecklistTasksAdded, json!({"checklist_message":chain,"tasks":[]}));
    check!(SuggestedPostApproved, json!({"suggested_post_message":chain,"send_date":1}));
    check!(
        SuggestedPostApprovalFailed,
        json!({"suggested_post_message":chain,"price":{"currency":"XTR","amount":5}})
    );
    check!(SuggestedPostDeclined, json!({"suggested_post_message":chain}));
    check!(SuggestedPostPaid, json!({"suggested_post_message":chain,"currency":"XTR"}));
    check!(SuggestedPostRefunded, json!({"suggested_post_message":chain,"reason":"post_deleted"}));
    check!(
        PollOptionAdded,
        json!({"poll_message":chain,"option_persistent_id":"p","option_text":"yes"})
    );
    check!(
        PollOptionDeleted,
        json!({"poll_message":chain,"option_persistent_id":"p","option_text":"yes"})
    );
}

#[test]
fn ron_preserves_existing_message_wire_support() {
    const ORDINARY: &str =
        r#"{message_id:1,date:1,chat:{id:1,type:"private",first_name:Some("T")},text:"outer"}"#;
    with_test_limit(limit(1), || {
        let message: Message = ron::from_str(ORDINARY).unwrap();
        assert_eq!(message.text(), Some("outer"));
        let emitted = ron::to_string(&message).unwrap();
        assert_eq!(
            ron::from_str::<Message>(&emitted).unwrap_err().code,
            ron::error::Error::ExpectedIdentifier
        );
        let unsupported_struct =
            r#"(message_id:1,date:1,chat:{id:1,type:"private",first_name:Some("T")},text:"outer")"#;
        assert_eq!(
            ron::from_str::<Message>(unsupported_struct).unwrap_err().code,
            ron::error::Error::ExpectedMap
        );
    });
}
