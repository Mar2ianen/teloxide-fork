use teloxide::types::PollType;

#[test]
fn existing_cbor_tags_and_future_tags_round_trip() {
    for (tag, expected) in [
        ("quiz", PollType::Quiz),
        ("regular", PollType::Regular),
        ("future_poll", PollType::Unknown("future_poll".into())),
    ] {
        let wire = serde_cbor::to_vec(&tag).unwrap();
        assert_eq!(serde_cbor::from_slice::<PollType>(&wire).unwrap(), expected);
        assert_eq!(serde_cbor::to_vec(&expected).unwrap(), wire);
    }
    assert!(serde_cbor::from_slice::<PollType>(&[0xf6]).is_err());
}
