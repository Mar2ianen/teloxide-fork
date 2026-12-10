use serde::Deserialize;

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
    Err {
        /// A dummy field. Used only for deserialization.
        #[allow(dead_code)]
        ok: False,

        #[serde(rename = "description")]
        error: ApiError,

        // // This field is present in the json sent by telegram, but isn't currently used anywhere
        // // and as such - ignored
        // error_code: u16,
        // Kept as a raw value (#223): the strict public
        // `ResponseParameters` shape must not reject the whole error
        // envelope when Telegram sends parameters this client version
        // does not know yet. Projection happens in `From` below.
        #[serde(rename = "parameters")]
        response_parameters: Option<serde_json::Value>,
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
fn project_response_parameters(
    parameters: Option<&serde_json::Value>,
) -> Option<ResponseParameters> {
    let object = parameters?.as_object()?;
    if let Some(value) = object.get("retry_after") {
        if let Ok(seconds) = serde_json::from_value::<Seconds>(value.clone()) {
            return Some(ResponseParameters::RetryAfter(seconds));
        }
    }
    if let Some(value) = object.get("migrate_to_chat_id") {
        if let Ok(chat_id) = serde_json::from_value::<ChatId>(value.clone()) {
            return Some(ResponseParameters::MigrateToChatId(chat_id));
        }
    }
    None
}

impl<R> From<TelegramResponse<R>> for ResponseResult<R> {
    fn from(this: TelegramResponse<R>) -> ResponseResult<R> {
        match this {
            TelegramResponse::Ok { response, .. } => Ok(response),
            TelegramResponse::Err { error, response_parameters, .. } => {
                match project_response_parameters(response_parameters.as_ref()) {
                    Some(ResponseParameters::RetryAfter(seconds)) => {
                        Err(RequestError::RetryAfter(seconds))
                    }
                    Some(ResponseParameters::MigrateToChatId(to)) => {
                        Err(RequestError::MigrateToChatId(to))
                    }
                    None => Err(RequestError::Api(error)),
                }
            }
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
        let val = serde_json::from_str::<TelegramResponse<Update>>(s).unwrap();

        assert!(matches!(
            val,
            TelegramResponse::Err { error: ApiError::TerminatedByOtherGetUpdates, .. }
        ));
    }

    #[test]
    fn parse_unknown() {
        let s = r#"{"ok":false,"error_code":111,"description":"Unknown description that won't match anything"}"#;
        let val = serde_json::from_str::<TelegramResponse<Update>>(s).unwrap();

        assert!(
            matches!(val, TelegramResponse::Err { error: ApiError::Unknown(s), .. } if s == "Unknown description that won't match anything")
        );
    }
}
