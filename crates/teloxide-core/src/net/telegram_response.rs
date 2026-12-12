use std::collections::BTreeMap;

use serde::{de::DeserializeOwned, Deserialize};
use serde_json::value::RawValue;

use crate::{
    requests::ResponseResult,
    types::{ChatId, False, ResponseParameters, Seconds, True},
    ApiError, RequestError,
};

#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum TelegramResponse<R> {
    Ok {
        /// A dummy field. Used only for deserialization.
        #[allow(dead_code)]
        ok: True,

        #[serde(rename = "result")]
        response: R,
    },
    #[serde(skip_deserializing)]
    Err {
        /// A dummy field. Used only for deserialization.
        #[allow(dead_code)]
        ok: False,

        #[serde(rename = "description")]
        error: ApiError,

        // // This field is present in the json sent by telegram, but isn't currently used anywhere
        // // and as such - ignored
        // error_code: u16,
        response_parameters: Option<ResponseParameters>,
    },
}

/// The single, shared projection from the raw `parameters` value to
/// the legacy public error semantics (#223), used by both the ordinary
/// and the `getUpdates` decode paths:
///
/// - a valid `retry_after` wins (checked first);
/// - otherwise a valid `migrate_to_chat_id`;
/// - unknown keys are ignored, so future parameters never reject an otherwise
///   valid error response;
/// - a known key with a malformed value is ignored independently (the other
///   known key may still apply);
/// - unknown-only, empty, non-object, or absent parameters project to `None`,
///   retaining the original `ApiError`.
///
/// The public `ResponseParameters` type itself keeps its strict
/// single-parameter wire shape for direct users.
fn project_response_parameters(parameters: Option<&RawValue>) -> Option<ResponseParameters> {
    // Capture scalar/member lexemes separately. A number outside the
    // JSON library's Value range in one member must not erase the others.
    // As with the preceding Value-based implementation, the last
    // occurrence wins for duplicate keys.
    let fields = serde_json::from_str::<BTreeMap<String, &RawValue>>(parameters?.get()).ok()?;
    fields
        .get("retry_after")
        .and_then(|v| serde_json::from_str::<Seconds>(v.get()).ok())
        .map(ResponseParameters::RetryAfter)
        .or_else(|| {
            fields
                .get("migrate_to_chat_id")
                .and_then(|v| serde_json::from_str::<ChatId>(v.get()).ok())
                .map(ResponseParameters::MigrateToChatId)
        })
}

impl<R> TelegramResponse<R> {
    pub(super) fn api_error(error: ApiError, parameters: Option<&RawValue>) -> Self {
        Self::Err { ok: False, error, response_parameters: project_response_parameters(parameters) }
    }
}

impl<R: DeserializeOwned> TelegramResponse<R> {
    pub(super) fn from_json(text: &str) -> serde_json::Result<Self> {
        #[derive(Deserialize)]
        struct RawErrorEnvelope<'a> {
            #[serde(rename = "ok")]
            _ok: False,
            description: ApiError,
            #[serde(borrow)]
            parameters: Option<&'a RawValue>,
        }

        // Keep the existing ordinary success decode. Error envelopes use raw
        // parameters, not the untagged enum's eager Serde content buffer.
        serde_json::from_str(text).or_else(|original_error| {
            serde_json::from_str::<RawErrorEnvelope<'_>>(text)
                .map(|wire| Self::api_error(wire.description, wire.parameters))
                .or(Err(original_error))
        })
    }
}

impl<R> From<TelegramResponse<R>> for ResponseResult<R> {
    fn from(this: TelegramResponse<R>) -> ResponseResult<R> {
        match this {
            TelegramResponse::Ok { response, .. } => Ok(response),
            TelegramResponse::Err { error, response_parameters, .. } => match response_parameters {
                Some(ResponseParameters::RetryAfter(seconds)) => {
                    Err(RequestError::RetryAfter(seconds))
                }
                Some(ResponseParameters::MigrateToChatId(to)) => {
                    Err(RequestError::MigrateToChatId(to))
                }
                None => Err(RequestError::Api(error)),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Update;

    #[test]
    fn parse_terminated_by_other_get_updates() {
        let s = r#"{"ok":false,"error_code":409,"description":"Conflict: terminated by other getUpdates request; make sure that only one bot instance is running"}"#;
        let val = TelegramResponse::<Update>::from_json(s).unwrap();

        assert!(matches!(
            val,
            TelegramResponse::Err { error: ApiError::TerminatedByOtherGetUpdates, .. }
        ));
    }

    #[test]
    fn parse_unknown() {
        let s = r#"{"ok":false,"error_code":111,"description":"Unknown description that won't match anything"}"#;
        let val = TelegramResponse::<Update>::from_json(s).unwrap();

        assert!(
            matches!(val, TelegramResponse::Err { error: ApiError::Unknown(s), .. } if s == "Unknown description that won't match anything")
        );
    }
}
