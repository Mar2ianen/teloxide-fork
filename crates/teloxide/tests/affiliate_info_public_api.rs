use teloxide::types::{AffiliateInfo, UserId};

#[test]
fn affiliate_info_exposes_all_fields_to_downstream_crates() {
    let info = AffiliateInfo {
        affiliate_user: None,
        affiliate_chat: None,
        commission_per_mille: 500,
        amount: -12,
        nanostar_amount: Some(-34),
    };

    assert_eq!(info.affiliate_user, None);
    assert_eq!(info.affiliate_chat, None);
    assert_eq!(info.commission_per_mille, 500);
    assert_eq!(info.amount, -12);
    assert_eq!(info.nanostar_amount, Some(-34));
    assert_eq!(info, info.clone());
}

#[test]
fn affiliate_info_preserves_the_wire_format_and_signed_refunds() {
    let json = serde_json::json!({
        "affiliate_user": {"id": 7, "is_bot": false, "first_name": "affiliate"},
        "affiliate_chat": {"id": -100123, "title": "affiliate chat", "type": "supergroup"},
        "commission_per_mille": 500,
        "amount": -12,
        "nanostar_amount": -34,
    });

    let info: AffiliateInfo = serde_json::from_value(json.clone()).unwrap();

    assert_eq!(info.affiliate_user.as_ref().map(|user| user.id), Some(UserId(7)));
    assert_eq!(info.affiliate_chat.as_ref().map(|chat| chat.id.0), Some(-100123));
    assert_eq!(info.commission_per_mille, 500);
    assert_eq!(info.amount, -12);
    assert_eq!(info.nanostar_amount, Some(-34));

    assert_eq!(serde_json::to_value(&info).unwrap(), json);
}
