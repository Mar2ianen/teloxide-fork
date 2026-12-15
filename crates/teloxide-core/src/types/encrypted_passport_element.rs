use serde::{Deserialize, Serialize};

use super::PassportFile;

/// Contains information about documents or other Telegram Passport elements
/// shared with the bot by the user.
///
/// [The official docs](https://core.telegram.org/bots/api#encryptedpassportelement).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct EncryptedPassportElement {
    /// Base64-encoded element hash for using in
    /// [`PassportElementErrorKind::Unspecified`].
    ///
    /// [`PassportElementErrorKind::Unspecified`]:
    /// crate::types::PassportElementErrorKind::Unspecified
    pub hash: String,

    #[serde(flatten)]
    pub kind: EncryptedPassportElementKind,
}

/// Discriminator of a Telegram Passport element: the wire `type` string.
///
/// This is the single canonical list of the 13 element types. It is the
/// dispatch key for [`EncryptedPassportElementKind`] and the `type` domain
/// of [`crate::types::PassportElementErrorUnspecified`] (re-exported there
/// as `PassportElementErrorUnspecifiedType`).
///
/// Old error-source names no longer denote an element:
///
/// ```compile_fail,E0599
/// use teloxide_core::types::PassportElementErrorUnspecifiedType;
/// let _ = PassportElementErrorUnspecifiedType::DataField;
/// ```
///
/// The old temporary-registration variant name no longer exists:
///
/// ```compile_fail,E0599
/// use teloxide_core::types::{
///     EncryptedPassportElementKind, EncryptedPassportElementTemporaryRegistration,
/// };
/// let _ = EncryptedPassportElementKind::EncryptedPassportElement(
///     EncryptedPassportElementTemporaryRegistration { files: Vec::new(), translation: None },
/// );
/// ```
///
/// The old mandatory-`selfie` construction no longer compiles; wrap the
/// file in `Some(...)` or pass `None`:
///
/// ```compile_fail,E0308
/// use teloxide_core::types::{EncryptedPassportElementPassport, PassportFile};
/// fn check(front: PassportFile, selfie: PassportFile) {
///     let _ = EncryptedPassportElementPassport {
///         data: String::new(),
///         front_side: front,
///         selfie,
///         translation: None,
///     };
/// }
/// ```
///
/// The element types are:
///
/// ```
/// use teloxide_core::types::PassportElementErrorUnspecifiedType;
/// let _ = PassportElementErrorUnspecifiedType::Passport;
/// ```
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum PassportElementType {
    PersonalDetails,
    Passport,
    DriverLicense,
    IdentityCard,
    InternalPassport,
    Address,
    UtilityBill,
    BankStatement,
    RentalAgreement,
    PassportRegistration,
    TemporaryRegistration,
    PhoneNumber,
    Email,
}

/// Kind of an [`EncryptedPassportElement`], dispatched explicitly by the
/// wire `type` discriminator ([`PassportElementType`]).
///
/// The temporary-registration variant is named `TemporaryRegistration`
/// after its wire value:
///
/// ```
/// use teloxide_core::types::{
///     EncryptedPassportElementKind, EncryptedPassportElementTemporaryRegistration,
/// };
/// let _ = EncryptedPassportElementKind::TemporaryRegistration(
///     EncryptedPassportElementTemporaryRegistration { files: Vec::new(), translation: None },
/// );
/// ```
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum EncryptedPassportElementKind {
    PersonalDetails(EncryptedPassportElementPersonalDetails),
    Passport(EncryptedPassportElementPassport),
    DriverLicense(EncryptedPassportElementDriverLicense),
    IdentityCard(EncryptedPassportElementIdentityCard),
    InternalPassport(EncryptedPassportElementInternalPassport),
    Address(EncryptedPassportElementAddress),
    UtilityBill(EncryptedPassportElementUtilityBill),
    BankStatement(EncryptedPassportElementBankStatement),
    RentalAgreement(EncryptedPassportElementRentalAgreement),
    PassportRegistration(EncryptedPassportElementPassportRegistration),
    TemporaryRegistration(EncryptedPassportElementTemporaryRegistration),
    PhoneNumber(EncryptedPassportElementPhoneNumber),
    Email(EncryptedPassportElementEmail),
}

impl EncryptedPassportElementKind {
    /// The [`PassportElementType`] discriminator of this element kind.
    #[must_use]
    pub const fn element_type(&self) -> PassportElementType {
        match self {
            Self::PersonalDetails(_) => PassportElementType::PersonalDetails,
            Self::Passport(_) => PassportElementType::Passport,
            Self::DriverLicense(_) => PassportElementType::DriverLicense,
            Self::IdentityCard(_) => PassportElementType::IdentityCard,
            Self::InternalPassport(_) => PassportElementType::InternalPassport,
            Self::Address(_) => PassportElementType::Address,
            Self::UtilityBill(_) => PassportElementType::UtilityBill,
            Self::BankStatement(_) => PassportElementType::BankStatement,
            Self::RentalAgreement(_) => PassportElementType::RentalAgreement,
            Self::PassportRegistration(_) => PassportElementType::PassportRegistration,
            Self::TemporaryRegistration(_) => PassportElementType::TemporaryRegistration,
            Self::PhoneNumber(_) => PassportElementType::PhoneNumber,
            Self::Email(_) => PassportElementType::Email,
        }
    }
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct EncryptedPassportElementPersonalDetails {
    ///  Base64-encoded encrypted Telegram Passport element data provided
    /// by the user, available for `personal_details`, `passport`,
    /// `driver_license`, `identity_card`, `internal_passport` and
    /// `address` types. Can be decrypted and verified using the
    /// accompanying [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub data: String,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct EncryptedPassportElementPassport {
    ///  Base64-encoded encrypted Telegram Passport element data provided
    /// by the user, available for `personal_details`, `passport`,
    /// `driver_license`, `identity_card`, `internal_passport` and
    /// `address` types. Can be decrypted and verified using the
    /// accompanying [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub data: String,

    /// Encrypted file with the front side of the document, provided by the
    /// user. Available for `passport`, `driver_license`, `identity_card`
    /// and `internal_passport`. The file can be decrypted and verified
    /// using the accompanying [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub front_side: PassportFile,

    /// Encrypted file with the selfie of the user holding a document,
    /// provided by the user; available for `passport`, `driver_license`,
    /// `identity_card` and `internal_passport`. The file can be decrypted
    /// and verified using the accompanying [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub selfie: Option<PassportFile>,

    /// Array of encrypted files with translated versions of documents
    /// provided by the user. Available if requested for `passport`,
    /// `driver_license`, `identity_card`, `internal_passport`,
    /// `utility_bill`, `bank_statement`, `rental_agreement`,
    /// `passport_registration` and `temporary_registration` types. Files
    /// can be decrypted and verified using the accompanying
    /// [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub translation: Option<Vec<PassportFile>>,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct EncryptedPassportElementDriverLicense {
    ///  Base64-encoded encrypted Telegram Passport element data provided
    /// by the user, available for `personal_details`, `passport`,
    /// `driver_license`, `identity_card`, `internal_passport` and
    /// `address` types. Can be decrypted and verified using the
    /// accompanying [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub data: String,

    /// Encrypted file with the front side of the document, provided by the
    /// user. Available for `passport`, `driver_license`, `identity_card`
    /// and `internal_passport`. The file can be decrypted and verified
    /// using the accompanying [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub front_side: PassportFile,

    /// Encrypted file with the reverse side of the document, provided by
    /// the user. Available for `driver_license` and `identity_card`. The
    /// file can be decrypted and verified using the accompanying
    /// [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub reverse_side: PassportFile,

    /// Encrypted file with the selfie of the user holding a document,
    /// provided by the user; available for `passport`, `driver_license`,
    /// `identity_card` and `internal_passport`. The file can be decrypted
    /// and verified using the accompanying [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub selfie: Option<PassportFile>,

    /// Array of encrypted files with translated versions of documents
    /// provided by the user. Available if requested for `passport`,
    /// `driver_license`, `identity_card`, `internal_passport`,
    /// `utility_bill`, `bank_statement`, `rental_agreement`,
    /// `passport_registration` and `temporary_registration` types. Files
    /// can be decrypted and verified using the accompanying
    /// [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub translation: Option<Vec<PassportFile>>,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct EncryptedPassportElementIdentityCard {
    ///  Base64-encoded encrypted Telegram Passport element data provided
    /// by the user, available for `personal_details`, `passport`,
    /// `driver_license`, `identity_card`, `internal_passport` and
    /// `address` types. Can be decrypted and verified using the
    /// accompanying [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub data: String,

    /// Encrypted file with the front side of the document, provided by the
    /// user. Available for `passport`, `driver_license`, `identity_card`
    /// and `internal_passport`. The file can be decrypted and verified
    /// using the accompanying [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub front_side: PassportFile,

    /// Encrypted file with the reverse side of the document, provided by
    /// the user. Available for `driver_license` and `identity_card`. The
    /// file can be decrypted and verified using the accompanying
    /// [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub reverse_side: PassportFile,

    /// Encrypted file with the selfie of the user holding a document,
    /// provided by the user; available for `passport`, `driver_license`,
    /// `identity_card` and `internal_passport`. The file can be decrypted
    /// and verified using the accompanying [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub selfie: Option<PassportFile>,

    /// Array of encrypted files with translated versions of documents
    /// provided by the user. Available if requested for `passport`,
    /// `driver_license`, `identity_card`, `internal_passport`,
    /// `utility_bill`, `bank_statement`, `rental_agreement`,
    /// `passport_registration` and `temporary_registration` types. Files
    /// can be decrypted and verified using the accompanying
    /// [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub translation: Option<Vec<PassportFile>>,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct EncryptedPassportElementInternalPassport {
    ///  Base64-encoded encrypted Telegram Passport element data provided
    /// by the user, available for `personal_details`, `passport`,
    /// `driver_license`, `identity_card`, `internal_passport` and
    /// `address` types. Can be decrypted and verified using the
    /// accompanying [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub data: String,

    /// Encrypted file with the front side of the document, provided by the
    /// user. Available for `passport`, `driver_license`, `identity_card`
    /// and `internal_passport`. The file can be decrypted and verified
    /// using the accompanying [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub front_side: PassportFile,

    /// Encrypted file with the selfie of the user holding a document,
    /// provided by the user; available for `passport`, `driver_license`,
    /// `identity_card` and `internal_passport`. The file can be decrypted
    /// and verified using the accompanying [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub selfie: Option<PassportFile>,

    /// Array of encrypted files with translated versions of documents
    /// provided by the user. Available if requested for `passport`,
    /// `driver_license`, `identity_card`, `internal_passport`,
    /// `utility_bill`, `bank_statement`, `rental_agreement`,
    /// `passport_registration` and `temporary_registration` types. Files
    /// can be decrypted and verified using the accompanying
    /// [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub translation: Option<Vec<PassportFile>>,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct EncryptedPassportElementAddress {
    ///  Base64-encoded encrypted Telegram Passport element data provided
    /// by the user, available for `personal_details`, `passport`,
    /// `driver_license`, `identity_card`, `internal_passport` and
    /// `address` types. Can be decrypted and verified using the
    /// accompanying [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub data: String,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct EncryptedPassportElementUtilityBill {
    /// Array of encrypted files with documents provided by the user,
    /// available for `utility_bill`, `bank_statement`, `rental_agreement`,
    /// `passport_registration` and `temporary_registration` types. Files
    /// can be decrypted and verified using the accompanying
    /// [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub files: Vec<PassportFile>,

    /// Array of encrypted files with translated versions of documents
    /// provided by the user. Available if requested for `passport`,
    /// `driver_license`, `identity_card`, `internal_passport`,
    /// `utility_bill`, `bank_statement`, `rental_agreement`,
    /// `passport_registration` and `temporary_registration` types. Files
    /// can be decrypted and verified using the accompanying
    /// [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub translation: Option<Vec<PassportFile>>,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct EncryptedPassportElementBankStatement {
    /// Array of encrypted files with documents provided by the user,
    /// available for `utility_bill`, `bank_statement`, `rental_agreement`,
    /// `passport_registration` and `temporary_registration` types. Files
    /// can be decrypted and verified using the accompanying
    /// [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub files: Vec<PassportFile>,

    /// Array of encrypted files with translated versions of documents
    /// provided by the user. Available if requested for `passport`,
    /// `driver_license`, `identity_card`, `internal_passport`,
    /// `utility_bill`, `bank_statement`, `rental_agreement`,
    /// `passport_registration` and `temporary_registration` types. Files
    /// can be decrypted and verified using the accompanying
    /// [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub translation: Option<Vec<PassportFile>>,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct EncryptedPassportElementRentalAgreement {
    /// Array of encrypted files with documents provided by the user,
    /// available for `utility_bill`, `bank_statement`, `rental_agreement`,
    /// `passport_registration` and `temporary_registration` types. Files
    /// can be decrypted and verified using the accompanying
    /// [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub files: Vec<PassportFile>,

    /// Array of encrypted files with translated versions of documents
    /// provided by the user. Available if requested for `passport`,
    /// `driver_license`, `identity_card`, `internal_passport`,
    /// `utility_bill`, `bank_statement`, `rental_agreement`,
    /// `passport_registration` and `temporary_registration` types. Files
    /// can be decrypted and verified using the accompanying
    /// [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub translation: Option<Vec<PassportFile>>,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct EncryptedPassportElementPassportRegistration {
    /// Array of encrypted files with documents provided by the user,
    /// available for `utility_bill`, `bank_statement`, `rental_agreement`,
    /// `passport_registration` and `temporary_registration` types. Files
    /// can be decrypted and verified using the accompanying
    /// [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub files: Vec<PassportFile>,

    /// Array of encrypted files with translated versions of documents
    /// provided by the user. Available if requested for `passport`,
    /// `driver_license`, `identity_card`, `internal_passport`,
    /// `utility_bill`, `bank_statement`, `rental_agreement`,
    /// `passport_registration` and `temporary_registration` types. Files
    /// can be decrypted and verified using the accompanying
    /// [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub translation: Option<Vec<PassportFile>>,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct EncryptedPassportElementTemporaryRegistration {
    /// Array of encrypted files with documents provided by the user,
    /// available for `utility_bill`, `bank_statement`, `rental_agreement`,
    /// `passport_registration` and `temporary_registration` types. Files
    /// can be decrypted and verified using the accompanying
    /// [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub files: Vec<PassportFile>,

    /// Array of encrypted files with translated versions of documents
    /// provided by the user. Available if requested for `passport`,
    /// `driver_license`, `identity_card`, `internal_passport`,
    /// `utility_bill`, `bank_statement`, `rental_agreement`,
    /// `passport_registration` and `temporary_registration` types. Files
    /// can be decrypted and verified using the accompanying
    /// [`EncryptedCredentials`].
    ///
    /// [`EncryptedCredentials`]:
    /// crate::types::EncryptedCredentials
    pub translation: Option<Vec<PassportFile>>,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct EncryptedPassportElementPhoneNumber {
    /// User's verified phone number, available only for `phone_number`
    /// type.
    pub phone_number: String,
}

#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct EncryptedPassportElementEmail {
    /// User's verified email address, available only for `email` type.
    pub email: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserialize_encrypted_passport_element_email() {
        let json = r#"{"type":"email", "hash": "123456", "email": "test@gmail.com"}"#;
        let actual = serde_json::from_str(json).unwrap();

        let expected = EncryptedPassportElement {
            hash: "123456".to_owned(),
            kind: EncryptedPassportElementKind::Email(EncryptedPassportElementEmail {
                email: "test@gmail.com".to_owned(),
            }),
        };
        assert_eq!(expected, actual);
    }

    // --- #234: the `type` discriminator must select the variant, keep
    // every field, and round-trip the tag. Regression: the old `untagged`
    // dispatch collapsed data-bearing documents into PersonalDetails and
    // files-bearing ones into UtilityBill, and serialization dropped `type`.
    const PF: &str = r#"{"file_id":"a","file_unique_id":"u","file_date":0}"#;

    fn element_json(tag: &str, extra: &str) -> String {
        format!(r#"{{"type":"{tag}","hash":"h",{extra}}}"#)
    }

    fn minimal_json(tag: &str) -> String {
        let pf = PF;
        match tag {
            "personal_details" | "address" => element_json(tag, r#""data":"d""#),
            "passport" | "internal_passport" => {
                element_json(tag, &format!(r#""data":"d","front_side":{pf}"#))
            }
            "driver_license" | "identity_card" => {
                element_json(tag, &format!(r#""data":"d","front_side":{pf},"reverse_side":{pf}"#))
            }
            "utility_bill"
            | "bank_statement"
            | "rental_agreement"
            | "passport_registration"
            | "temporary_registration" => element_json(tag, &format!(r#""files":[{pf}]"#)),
            "phone_number" => element_json(tag, r#""phone_number":"+1""#),
            "email" => element_json(tag, r#""email":"a@b.c""#),
            other => panic!("unknown tag {other}"),
        }
    }

    const ALL_TAGS: [&str; 13] = [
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

    // Pinned-oracle disposition (#234/#241):
    //
    // Frozen Bot API 10.5 IR (`src/codegen/bot_api_ir.json`, api_version
    // 10.5.0) defines `EncryptedPassportElement.type` as one of the 13
    // strings in `ALL_TAGS`, with per-type fields `data`, `front_side`,
    // `reverse_side`, `selfie`, `translation`, `files`, `phone_number`
    // and `email`, plus the shared `hash`; `PassportFile` as
    // `file_id`/`file_unique_id`/`file_size`/`file_date` (the pinned
    // server serializer omits a zero/absent size, so both shapes are
    // exercised below); and `PassportData` as `data` + `credentials`.
    // The rich fixtures cite those field sets 1:1 with synthetic values
    // and assert whole-`Value` equality, not field presence.
    //
    // No callable pinned TDLib/Bot API server conversion seam for
    // Passport exists in-tree: the pinned TDLib oracle in
    // `fuzz/entity-proptest/tdlib-oracle` (extract-tba.py /
    // primitives.h) exposes only `tba-command` and `tba-entity` ops
    // (BotCommand / MessageEntity) plus markdown rendering, and no
    // passport op. That seam is therefore explicitly unsupported here
    // rather than fabricated; the frozen-IR `Value` equality below is
    // the oracle, and the missing server-converter seam is a residual
    // gap recorded in BC-021-30/31.
    fn pf_json(name: &str, with_size: bool) -> String {
        if with_size {
            format!(
                r#"{{"file_id":"fid-{name}","file_unique_id":"uniq-{name}","file_size":4242,"file_date":1700000000}}"#
            )
        } else {
            format!(
                r#"{{"file_id":"fid-{name}","file_unique_id":"uniq-{name}","file_date":1700000000}}"#
            )
        }
    }

    fn rich_element_json(tag: &str, extra: &str) -> String {
        format!(r#"{{"type":"{tag}","hash":"hash-{tag}",{extra}}}"#)
    }

    fn rich_fixtures() -> Vec<String> {
        // Fields after `hash`: `data` for the document types,
        // `translation` wherever the frozen contract allows it.
        let doc = |tag: &str, front: bool, selfie: Option<bool>, reverse: Option<bool>| {
            let mut extra = format!(
                r#""data":"data-{tag}","front_side":{}"#,
                pf_json(&format!("{tag}-front"), front)
            );
            if let Some(with_size) = reverse {
                extra += &format!(
                    r#","reverse_side":{}"#,
                    pf_json(&format!("{tag}-reverse"), with_size)
                );
            }
            if let Some(with_size) = selfie {
                extra += &format!(r#","selfie":{}"#, pf_json(&format!("{tag}-selfie"), with_size));
            }
            extra +=
                &format!(r#","translation":[{}]"#, pf_json(&format!("{tag}-translation"), !front));
            rich_element_json(tag, &extra)
        };
        let files = |tag: &str| {
            rich_element_json(
                tag,
                &format!(
                    r#""files":[{},{}],"translation":[{}]"#,
                    pf_json(&format!("{tag}-file1"), true),
                    pf_json(&format!("{tag}-file2"), false),
                    pf_json(&format!("{tag}-translation"), true),
                ),
            )
        };
        vec![
            rich_element_json("personal_details", r#""data":"data-personal_details""#),
            doc("passport", true, Some(false), None),
            doc("passport", false, None, None),
            doc("driver_license", true, Some(true), Some(false)),
            doc("driver_license", false, None, Some(true)),
            doc("identity_card", false, Some(true), Some(true)),
            doc("identity_card", true, None, Some(false)),
            doc("internal_passport", true, Some(false), None),
            doc("internal_passport", false, None, None),
            rich_element_json("address", r#""data":"data-address""#),
            files("utility_bill"),
            files("bank_statement"),
            files("rental_agreement"),
            files("passport_registration"),
            files("temporary_registration"),
            rich_element_json("phone_number", r#""phone_number":"+1-555-0100""#),
            rich_element_json("email", r#""email":"user@example.com""#),
        ]
    }

    #[test]
    fn all_13_types_keep_tag_and_fields() {
        let cases = rich_fixtures();
        // 13 rich types + the selfie-absent variant of each of the four
        // document types (passport, driver_license, identity_card,
        // internal_passport).
        assert_eq!(cases.len(), 17);
        let mut tags = Vec::new();
        for json in &cases {
            let input: serde_json::Value = serde_json::from_str(json).unwrap();
            let tag = input["type"].as_str().unwrap().to_owned();
            tags.push(tag.clone());
            let element: EncryptedPassportElement =
                serde_json::from_str(json).unwrap_or_else(|e| panic!("{tag}: {e}"));
            assert_eq!(
                serde_json::to_value(element.kind.element_type()).unwrap(),
                tag,
                "{tag}: element_type() disagrees with the wire tag"
            );
            let out = serde_json::to_value(&element).unwrap();
            assert_eq!(
                input, out,
                "{tag}: full JSON Value must round-trip (tag, hash and every field value)"
            );
        }
        for tag in ALL_TAGS {
            assert!(tags.contains(&tag.to_owned()), "{tag} missing from rich fixtures");
        }
    }

    #[test]
    fn element_type_matches_wire_tag_for_all_13() {
        for tag in ALL_TAGS {
            let element: EncryptedPassportElement =
                serde_json::from_str(&minimal_json(tag)).unwrap();
            let wire = serde_json::to_value(element.kind.element_type()).unwrap();
            assert_eq!(wire, tag, "{tag}");
        }
    }

    #[test]
    fn passport_selfie_is_optional_when_absent_and_preserved_when_present() {
        // Absent selfie: still a Passport (not PersonalDetails), no key out.
        let absent = element_json("passport", &format!(r#""data":"d","front_side":{PF}"#));
        let element: EncryptedPassportElement = serde_json::from_str(&absent).unwrap();
        let EncryptedPassportElementKind::Passport(passport) = &element.kind else {
            panic!("expected Passport, got {:?}", element.kind);
        };
        assert_eq!(passport.selfie, None);
        let out = serde_json::to_value(&element).unwrap();
        assert_eq!(out["type"], "passport");
        assert!(out.get("selfie").is_none(), "{out}");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&absent).unwrap(),
            out,
            "absent-selfie passport must round-trip as a whole Value"
        );

        // Present selfie: preserved verbatim.
        let present =
            element_json("passport", &format!(r#""data":"d","front_side":{PF},"selfie":{PF}"#));
        let element: EncryptedPassportElement = serde_json::from_str(&present).unwrap();
        let out = serde_json::to_value(&element).unwrap();
        assert_eq!(out["type"], "passport");
        assert_eq!(out["selfie"]["file_id"], "a", "{out}");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&present).unwrap(),
            out,
            "present-selfie passport must round-trip as a whole Value"
        );
    }

    #[test]
    fn passport_element_inside_passport_data() {
        // NOTE: RON round-trip is not asserted here: on the pre-fix base,
        // RON decode of this flatten shape already fails with
        // ExpectedIdentifier (quoted map keys from flatten buffering), for
        // every variant. That is a pre-existing RON limitation of the
        // type, recorded in BC-021-30, not a regression of the tag fix.
        // (Re-verified on this branch by `ron_decode_failure_is_pinned`.)
        let driver_license = rich_element_json(
            "driver_license",
            &format!(
                r#""data":"data-driver_license","front_side":{},"reverse_side":{},"selfie":{},"translation":[{}]"#,
                pf_json("nested-front", true),
                pf_json("nested-reverse", false),
                pf_json("nested-selfie", true),
                pf_json("nested-translation", false),
            ),
        );
        let email = rich_element_json("email", r#""email":"nested@example.com""#);
        let json = format!(
            r#"{{"data":[{driver_license},{email}],"credentials":{{"data":"d","hash":"h","secret":"s"}}}}"#
        );
        let input: serde_json::Value = serde_json::from_str(&json).unwrap();
        let data: crate::types::PassportData = serde_json::from_str(&json).unwrap();
        assert_eq!(data.data.len(), 2);
        assert_eq!(data.data[0].kind.element_type(), PassportElementType::DriverLicense);
        assert_eq!(data.data[1].kind.element_type(), PassportElementType::Email);
        let out = serde_json::to_value(&data).unwrap();
        assert_eq!(out["data"][0]["type"], "driver_license");
        assert_eq!(
            input, out,
            "full PassportData JSON round-trip must preserve every nested field"
        );
    }

    #[test]
    fn ron_decode_failure_is_pinned() {
        // Re-verified on fix/passport-element-discriminator: RON encode
        // succeeds (quoted map keys from flatten buffering) but decode
        // fails with ExpectedIdentifier at the first quoted key, for
        // every variant. This predates the tag fix (same failure on the
        // pre-fix base) and is recorded as an explicit exclusion in
        // BC-021-30. Pinning the error here means a future RON fix must
        // update this test and the BC evidence deliberately.
        let element: EncryptedPassportElement =
            serde_json::from_str(&minimal_json("passport")).unwrap();
        let encoded = ron::to_string(&element).unwrap();
        let err = ron::from_str::<EncryptedPassportElement>(&encoded).unwrap_err();
        assert!(
            err.to_string().contains("Expected identifier"),
            "unexpected RON decode error: {err} (encoded: {encoded})"
        );
    }

    #[test]
    #[ignore = "pre-existing RON flatten decode failure (ExpectedIdentifier); see BC-021-30; \
                remove the ignore when the RON shape is fixed"]
    fn ron_round_trip_passport_element() {
        let element: EncryptedPassportElement =
            serde_json::from_str(&minimal_json("passport")).unwrap();
        let encoded = ron::to_string(&element).unwrap();
        assert_eq!(ron::from_str::<EncryptedPassportElement>(&encoded).unwrap(), element);
    }

    #[test]
    fn unknown_and_missing_tag_are_not_personal_details() {
        let unknown = element_json("bogus", r#""data":"d""#);
        assert!(
            serde_json::from_str::<EncryptedPassportElement>(&unknown).is_err(),
            "unknown tag must not collapse into PersonalDetails"
        );
        let missing = r#"{"hash":"h","data":"d"}"#;
        assert!(
            serde_json::from_str::<EncryptedPassportElement>(missing).is_err(),
            "missing tag must not collapse into PersonalDetails"
        );
    }

    #[test]
    fn duplicate_tag_rejected_and_tag_position_independent() {
        for json in [
            r#"{"type":"email","type":"email","hash":"h","email":"a@b.c"}"#,
            r#"{"type":"email","type":"passport","hash":"h","email":"a@b.c"}"#,
        ] {
            assert!(
                serde_json::from_str::<EncryptedPassportElement>(json).is_err(),
                "duplicate tag must be rejected: {json}"
            );
        }
        // `type` need not be the first key.
        let reordered = r#"{"hash":"h","email":"a@b.c","type":"email"}"#;
        let element: EncryptedPassportElement = serde_json::from_str(reordered).unwrap();
        assert_eq!(element.kind.element_type(), PassportElementType::Email);
    }
}
