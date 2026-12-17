use telorite::types::StarAmount;

#[test]
fn numerically_equal_star_amounts_keep_distinct_cbor_shapes() {
    let absent = StarAmount { amount: 0, nanostar_amount: None };
    let zero = StarAmount { amount: 0, nanostar_amount: Some(0) };
    assert_eq!(absent, zero);
    let absent_wire = serde_cbor::to_vec(&absent).unwrap();
    let zero_wire = serde_cbor::to_vec(&zero).unwrap();
    assert_ne!(absent_wire, zero_wire);
    let absent_back: StarAmount = serde_cbor::from_slice(&absent_wire).unwrap();
    let zero_back: StarAmount = serde_cbor::from_slice(&zero_wire).unwrap();
    assert_eq!(absent_back.nanostar_amount, None);
    assert_eq!(zero_back.nanostar_amount, Some(0));
}

#[test]
fn ton_payout_rejects_negative_cbor_and_preserves_valid_values() {
    use telorite::types::SuggestedPostPaid;

    let manual = |amount| SuggestedPostPaid {
        suggested_post_message: None,
        currency: "TON".into(),
        amount,
        star_amount: None,
    };
    let message = "paid amount cannot be negative";
    let error = serde_cbor::to_vec(&manual(Some(-1))).unwrap_err();
    assert!(error.to_string().contains(message));
    let negative =
        serde_cbor::to_vec(&serde_json::json!({"currency": "TON", "amount": -1})).unwrap();
    let error = serde_cbor::from_slice::<SuggestedPostPaid>(&negative).unwrap_err();
    assert!(error.to_string().contains(message));

    for amount in [None, Some(0), Some(i64::from(u32::MAX) + 1)] {
        let wire = serde_cbor::to_vec(&manual(amount)).unwrap();
        assert_eq!(serde_cbor::from_slice::<SuggestedPostPaid>(&wire).unwrap().amount, amount);
    }
}
