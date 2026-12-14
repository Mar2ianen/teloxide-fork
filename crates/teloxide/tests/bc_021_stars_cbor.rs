use teloxide::types::StarAmount;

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
