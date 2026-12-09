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
        #[serde(rename = "parameters", default, deserialize_with = "deserialize_parameters")]
        response_parameters: Option<ResponseParameters>,
    },
}

/// Projects the `parameters` object of an error response onto the released
/// [`ResponseParameters`] shape.
///
/// Telegram may add new hints to `parameters` at any time. Unknown fields and
/// malformed known values are therefore ignored instead of rejecting the
/// surrounding error response: the original [`ApiError`] is more useful than a
/// JSON diagnostic. When both known hints are present, `retry_after` wins
/// because throttling adaptors consume it directly.
pub(crate) fn legacy_response_parameters(value: &serde_json::Value) -> Option<ResponseParameters> {
    let object = value.as_object()?;

    if let Some(retry_after) = object
        .get("retry_after")
        .and_then(|value| serde_json::from_value::<Seconds>(value.clone()).ok())
    {
        return Some(ResponseParameters::RetryAfter(retry_after));
    }

    object
        .get("migrate_to_chat_id")
        .and_then(|value| serde_json::from_value::<ChatId>(value.clone()).ok())
        .map(ResponseParameters::MigrateToChatId)
}

fn deserialize_parameters<'de, D>(deserializer: D) -> Result<Option<ResponseParameters>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.as_ref().and_then(legacy_response_parameters))
}

impl<R> From<TelegramResponse<R>> for ResponseResult<R> {
    fn from(this: TelegramResponse<R>) -> ResponseResult<R> {
        match this {
            TelegramResponse::Ok { response, .. } => Ok(response),
            TelegramResponse::Err { response_parameters: Some(params), .. } => Err(match params {
                ResponseParameters::RetryAfter(i) => RequestError::RetryAfter(i),
                ResponseParameters::MigrateToChatId(to) => RequestError::MigrateToChatId(to),
            }),
            TelegramResponse::Err { error, .. } => Err(RequestError::Api(error)),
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
