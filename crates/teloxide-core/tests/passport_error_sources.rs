use serde_json::{json, Value};
use teloxide_core::{
    payloads::SetPassportDataErrors,
    types::{
        PassportElementError, PassportElementErrorDataField as Data,
        PassportElementErrorDataFieldType as DataType, PassportElementErrorFile as File,
        PassportElementErrorFileType as FileType, PassportElementErrorFiles as Files,
        PassportElementErrorFilesType as FilesType, PassportElementErrorFrontSide as FrontSide,
        PassportElementErrorFrontSideType as FrontSideType, PassportElementErrorKind as Kind,
        PassportElementErrorReverseSide as ReverseSide,
        PassportElementErrorReverseSideType as ReverseSideType,
        PassportElementErrorSelfie as Selfie, PassportElementErrorSelfieType as SelfieType,
        PassportElementErrorTranslationFile as TranslationFile,
        PassportElementErrorTranslationFileType as TranslationFileType,
        PassportElementErrorTranslationFiles as TranslationFiles,
        PassportElementErrorTranslationFilesType as TranslationFilesType,
        PassportElementErrorUnspecified as Unspecified,
        PassportElementErrorUnspecifiedType as UnspecifiedType, UserId,
    },
};

#[test]
fn all_passport_error_sources_keep_distinct_discriminators_and_payload_keys() {
    // All values are synthetic. Constructors and setters exercise the client
    // API; the explicit fixtures independently specify its wire contract.
    let cases = [
        (
            Kind::DataField(
                Data::new(DataType::Passport, "old", "aA==")
                    .r#type(DataType::PersonalDetails)
                    .field_name("first_name")
                    .data_hash("YQ=="),
            ),
            json!({"source":"data","type":"personal_details","field_name":"first_name","data_hash":"YQ=="}),
        ),
        (
            Kind::FrontSide(
                FrontSide::new(FrontSideType::Passport, "aA==")
                    .r#type(FrontSideType::IdentityCard)
                    .file_hash("Yg=="),
            ),
            json!({"source":"front_side","type":"identity_card","file_hash":"Yg=="}),
        ),
        (
            Kind::ReverseSide(
                ReverseSide::new(ReverseSideType::IdentityCard, "aA==")
                    .r#type(ReverseSideType::DriverLicense)
                    .file_hash("Yw=="),
            ),
            json!({"source":"reverse_side","type":"driver_license","file_hash":"Yw=="}),
        ),
        (
            Kind::Selfie(
                Selfie::new(SelfieType::Passport, "aA==")
                    .r#type(SelfieType::InternalPassport)
                    .file_hash("ZA=="),
            ),
            json!({"source":"selfie","type":"internal_passport","file_hash":"ZA=="}),
        ),
        (
            Kind::File(
                File::new(FileType::BankStatement, "aA==")
                    .r#type(FileType::UtilityBill)
                    .file_hash("ZQ=="),
            ),
            json!({"source":"file","type":"utility_bill","file_hash":"ZQ=="}),
        ),
        (
            Kind::Files(
                Files::new(FilesType::BankStatement, ["aA==".to_owned()])
                    .r#type(FilesType::RentalAgreement)
                    .file_hashes(["Zg==".to_owned(), "Zw==".to_owned()]),
            ),
            json!({"source":"files","type":"rental_agreement","file_hashes":["Zg==","Zw=="]}),
        ),
        (
            Kind::TranslationFile(
                TranslationFile::new(TranslationFileType::Passport, "aA==")
                    .r#type(TranslationFileType::BankStatement)
                    .file_hash("aA=="),
            ),
            json!({"source":"translation_file","type":"bank_statement","file_hash":"aA=="}),
        ),
        (
            Kind::TranslationFiles(
                TranslationFiles::new(TranslationFilesType::Passport, ["aA==".to_owned()])
                    .r#type(TranslationFilesType::TemporaryRegistration)
                    .file_hashes(["aQ==".to_owned(), "ag==".to_owned()]),
            ),
            json!({"source":"translation_files","type":"temporary_registration","file_hashes":["aQ==","ag=="]}),
        ),
        (
            Kind::Unspecified(
                Unspecified::new(UnspecifiedType::Passport, "aA==")
                    .r#type(UnspecifiedType::PassportRegistration)
                    .element_hash("aw=="),
            ),
            json!({"source":"unspecified","type":"passport_registration","element_hash":"aw=="}),
        ),
    ];
    let mut typed = Vec::new();
    let mut golden = Vec::new();
    for (kind, mut expected) in cases {
        let message = format!("correct {}", expected["source"].as_str().unwrap());
        expected["message"] = Value::String(message.clone());
        let error =
            PassportElementError::new("old message", kind.clone()).kind(kind).message(message);
        assert_eq!(serde_json::to_value(&error).unwrap(), expected);
        assert_eq!(
            serde_json::from_value::<PassportElementError>(expected.clone()).unwrap(),
            error
        );
        typed.push(error);
        golden.push(expected);
    }

    assert_eq!(
        serde_json::to_value(SetPassportDataErrors::new(UserId(42), typed)).unwrap(),
        json!({"user_id":42,"errors":golden}),
    );
}

mod support;

#[tokio::test]
async fn set_passport_data_errors_sends_all_unspecified_element_types() {
    use serde_json::{json, Value};
    use std::{io::Write, net::TcpListener, thread, time::Duration};
    use teloxide_core::prelude::*;

    // Pinned Bot API Client.cpp at 5df614c91dab8662cfbb24a501ec89949fdcfebb:
    // get_passport_element_type (20769–20810) and the unspecified source
    // branch (12355–12364). This test checks our request, not the server.
    let tags = [
        "personal_details",
        "passport",
        "driver_license",
        "identity_card",
        "internal_passport",
        "address",
        "utility_bill",
        "bank_statement",
        "rental_agreement",
        "passport_registration",
        "temporary_registration",
        "phone_number",
        "email",
    ];
    let typed = tags.map(|tag| {
        let kind = serde_json::from_value::<UnspecifiedType>(json!(tag)).unwrap();
        PassportElementError {
            message: "Synthetic fixture".into(),
            kind: Kind::Unspecified(Unspecified::new(kind, "aA==")),
        }
    });
    let wire = json!({
        "user_id": 42,
        "errors": tags.map(|tag| json!({
            "message": "Synthetic fixture",
            "source": "unspecified",
            "type": tag,
            "element_hash": "aA==",
        })),
    });

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let peer = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let request = support::read_http_request(&mut stream);
        let boundary = request.windows(4).position(|bytes| bytes == b"\r\n\r\n").unwrap();
        let headers = std::str::from_utf8(&request[..boundary]).unwrap();
        assert_eq!(
            headers.lines().next(),
            Some("POST /bot123:fixture/SetPassportDataErrors HTTP/1.1")
        );
        let actual: Value = serde_json::from_slice(&request[boundary + 4..]).unwrap();
        assert_eq!(actual, wire);

        let body = r#"{"ok":true,"result":true}"#;
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
             {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    let client =
        reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(5)).build().unwrap();
    let bot = Bot::with_client("123:fixture", client).set_api_url(url);
    bot.set_passport_data_errors(UserId(42), typed).await.unwrap();
    peer.join().unwrap();
}
