use telorite::types::{ButtonRequest, KeyboardButton, KeyboardButtonPollType};

#[test]
fn keyboard_button_preserves_typed_cbor_actions() {
    for button in [
        KeyboardButton::new("contact").request(ButtonRequest::Contact),
        KeyboardButton::new("poll").request(ButtonRequest::Poll(KeyboardButtonPollType::Quiz)),
        KeyboardButton::new("plain"),
    ] {
        let wire = serde_cbor::to_vec(&button).unwrap();
        assert_eq!(serde_cbor::from_slice::<KeyboardButton>(&wire).unwrap(), button);
    }
}

#[test]
fn keyboard_button_rejects_duplicate_cbor_action_before_normalization() {
    // Definite map: text, request_contact, request_contact.
    let mut wire = vec![0xa3, 0x64, b't', b'e', b'x', b't', 0x61, b'x'];
    for _ in 0..2 {
        wire.push(0x6f);
        wire.extend_from_slice(b"request_contact");
        wire.push(0xf5);
    }
    assert!(serde_cbor::from_slice::<KeyboardButton>(&wire).is_err());
}
