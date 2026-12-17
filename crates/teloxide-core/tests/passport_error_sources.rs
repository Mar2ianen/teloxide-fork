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
