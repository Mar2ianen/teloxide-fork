use teloxide::types::{EncryptedPassportElement, PassportElementType};

#[test]
fn passport_element_round_trips_through_cbor_with_tag() {
    // BC-021-30 (#234): the discriminator must survive CBOR, not only JSON.
    let json = r#"{"type":"passport","hash":"h","data":"d","front_side":{"file_id":"a","file_unique_id":"u","file_date":0}}"#;
    let element: EncryptedPassportElement = serde_json::from_str(json).unwrap();
    let wire = serde_cbor::to_vec(&element).unwrap();
    let back: EncryptedPassportElement = serde_cbor::from_slice(&wire).unwrap();
    assert_eq!(back, element);
    assert_eq!(back.kind.element_type(), PassportElementType::Passport);
}
