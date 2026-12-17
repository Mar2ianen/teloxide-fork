use telorite::types::{EncryptedPassportElement, PassportElementType};

fn cbor_round_trip(json: &str) -> EncryptedPassportElement {
    let element: EncryptedPassportElement = serde_json::from_str(json).unwrap();
    let wire = serde_cbor::to_vec(&element).unwrap();
    let back: EncryptedPassportElement = serde_cbor::from_slice(&wire).unwrap();
    assert_eq!(back, element, "CBOR round-trip changed the element: {json}");
    // The tag must survive CBOR as JSON does.
    assert_eq!(
        serde_json::to_value(&back).unwrap(),
        serde_json::from_str::<serde_json::Value>(json).unwrap(),
        "CBOR round-trip changed the wire shape: {json}"
    );
    back
}

#[test]
fn passport_element_round_trips_through_cbor_with_tag() {
    // BC-021-30 (#234): the discriminator must survive CBOR, not only JSON.
    let json = r#"{"type":"passport","hash":"h","data":"d","front_side":{"file_id":"a","file_unique_id":"u","file_date":0}}"#;
    let back = cbor_round_trip(json);
    assert_eq!(back.kind.element_type(), PassportElementType::Passport);
}

#[test]
fn passport_with_selfie_and_translation_round_trips_through_cbor() {
    // BC-021-30: selfie present, translation present, and PassportFile
    // with file_size all survive CBOR.
    let json = r#"{"type":"passport","hash":"h-passport","data":"d","front_side":{"file_id":"f","file_unique_id":"fu","file_size":10,"file_date":1700000000},"selfie":{"file_id":"s","file_unique_id":"su","file_date":1700000001},"translation":[{"file_id":"t","file_unique_id":"tu","file_size":20,"file_date":1700000002}]}"#;
    let back = cbor_round_trip(json);
    assert_eq!(back.kind.element_type(), PassportElementType::Passport);
}

#[test]
fn more_variants_round_trip_through_cbor() {
    // BC-021-30: a document without selfie, a files-bearing element with
    // translation, and a data-less email element.
    let cases = [
        (
            PassportElementType::DriverLicense,
            r#"{"type":"driver_license","hash":"h-dl","data":"d","front_side":{"file_id":"f","file_unique_id":"fu","file_date":0},"reverse_side":{"file_id":"r","file_unique_id":"ru","file_size":33,"file_date":1},"translation":[{"file_id":"t","file_unique_id":"tu","file_date":2}]}"#,
        ),
        (
            PassportElementType::UtilityBill,
            r#"{"type":"utility_bill","hash":"h-ub","files":[{"file_id":"f1","file_unique_id":"u1","file_size":11,"file_date":3},{"file_id":"f2","file_unique_id":"u2","file_date":4}],"translation":[{"file_id":"t","file_unique_id":"tu","file_date":5}]}"#,
        ),
        (
            PassportElementType::Email,
            r#"{"type":"email","hash":"h-email","email":"user@example.com"}"#,
        ),
        (
            PassportElementType::TemporaryRegistration,
            r#"{"type":"temporary_registration","hash":"h-tr","files":[{"file_id":"f","file_unique_id":"u","file_date":6}]}"#,
        ),
    ];
    for (expected_type, json) in cases {
        let back = cbor_round_trip(json);
        assert_eq!(back.kind.element_type(), expected_type, "{json}");
    }
}
