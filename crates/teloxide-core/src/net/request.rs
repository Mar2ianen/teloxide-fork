use std::{
    any::{Any, TypeId},
    sync::Arc,
    time::Duration,
};

use reqwest::{
    header::{HeaderValue, CONTENT_TYPE},
    Client, Response,
};
use serde::{de::DeserializeOwned, Deserialize};

use crate::{
    net::TelegramResponse,
    requests::ResponseResult,
    types::{False, QuarantinedUpdate, ResponseParameters, True},
    ApiError, RequestError,
};

const DELAY_ON_SERVER_ERROR: Duration = Duration::from_secs(10);
const RESPONSE_DESERIALIZATION_RED_ZONE: usize = 2 * 1024 * 1024;
const RESPONSE_DESERIALIZATION_STACK_SIZE: usize = 8 * 1024 * 1024;
/// Upper bound for a materialized Telegram JSON response body. File
/// downloads stream separately and never pass through here; metadata
/// responses (including `getUpdates` batches) fit comfortably in this.
const MAX_RESPONSE_BYTES: usize = 32 * 1024 * 1024;

pub async fn request_multipart<T>(
    client: &Client,
    token: &str,
    api_url: reqwest::Url,
    method_name: &str,
    params: reqwest::multipart::Form,
    _timeout_hint: Option<Duration>,
) -> ResponseResult<T>
where
    T: DeserializeOwned + 'static,
{
    // Workaround for [#460]
    //
    // Telegram has some methods that return either `Message` or `True` depending on
    // the used arguments we model this as `...` and `..._inline` pairs of methods.
    //
    // Currently inline versions have wrong Payload::NAME (ie with the "Inline"
    // suffix). This removes the suffix allowing to call the right telegram method.
    // Note that currently there are no normal telegram methods ending in "Inline",
    // so this is fine.
    //
    // [#460]: https://github.com/teloxide/teloxide/issues/460
    let method_name = method_name.trim_end_matches("Inline");

    let builder =
        client.post(crate::net::method_url(api_url, token, method_name)).multipart(params);
    let request = super::with_default_timeout(builder).build()?;

    // The payload timeout hint is intentionally not applied here: the
    // client's configured timeout governs (see `Payload::timeout_hint`
    // for the precedence contract). Kept as a parameter so a future
    // per-request-deadline policy can be implemented without plumbing
    // changes through `Bot::execute_*`.

    let text = execute_for_text(client, request).await?;
    deserialize_response(text)
}

pub async fn request_json<T>(
    client: &Client,
    token: &str,
    api_url: reqwest::Url,
    method_name: &str,
    params: Vec<u8>,
    _timeout_hint: Option<Duration>,
) -> ResponseResult<T>
where
    T: DeserializeOwned + 'static,
{
    // Workaround for [#460]
    //
    // Telegram has some methods that return either `Message` or `True` depending on
    // the used arguments we model this as `...` and `..._inline` pairs of methods.
    //
    // Currently inline versions have wrong Payload::NAME (ie with the "Inline"
    // suffix). This removes the suffix allowing to call the right telegram method.
    // Note that currently there are no normal telegram methods ending in "Inline",
    // so this is fine.
    //
    // [#460]: https://github.com/teloxide/teloxide/issues/460
    let method_name = method_name.trim_end_matches("Inline");

    let builder = client
        .post(crate::net::method_url(api_url, token, method_name))
        .header(CONTENT_TYPE, HeaderValue::from_static("application/json"))
        .body(params);
    let request = super::with_default_timeout(builder).build()?;

    // The payload timeout hint is intentionally not applied here: the
    // client's configured timeout governs (see `Payload::timeout_hint`
    // for the precedence contract). Kept as a parameter so a future
    // per-request-deadline policy can be implemented without plumbing
    // changes through `Bot::execute_*`.

    let text = execute_for_text(client, request).await?;
    deserialize_response(text)
}

#[cfg(not(all(target_os = "emscripten", feature = "workers")))]
async fn execute_for_text(client: &Client, request: reqwest::Request) -> ResponseResult<String> {
    response_text(client.execute(request).await?).await
}

#[cfg(all(target_os = "emscripten", feature = "workers"))]
async fn execute_for_text(client: &Client, request: reqwest::Request) -> ResponseResult<String> {
    // All JS values are created and polled in the Worker LocalSet. Only pure
    // Rust request data crosses into the task, and only a String/error comes out.
    // Request/Requester keep their existing Send-future contracts.
    struct CancelOnDrop(tokio::task::AbortHandle);
    impl Drop for CancelOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }

    let timeout = request.timeout().copied().unwrap_or(Duration::from_secs(17));
    let client = client.clone();
    let task = tokio::task::spawn_local(async move {
        tokio::time::timeout(timeout, async { response_text(client.execute(request).await?).await })
            .await
            .map_err(|_| RequestError::from(reqwest::workers_timeout()))?
    });
    let _cancel = CancelOnDrop(task.abort_handle());
    task.await.map_err(|_| {
        RequestError::Io(Arc::new(std::io::Error::new(
            std::io::ErrorKind::Interrupted,
            "Worker Fetch task interrupted",
        )))
    })?
}

async fn response_text(mut response: Response) -> ResponseResult<String> {
    if response.status().is_server_error() {
        tokio::time::sleep(DELAY_ON_SERVER_ERROR).await;
    }
    if response.content_length().is_some_and(|len| len > MAX_RESPONSE_BYTES as u64) {
        return Err(response_too_large_error());
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        append_response_chunk(&mut bytes, &chunk)?;
    }
    String::from_utf8(bytes).map_err(|error| {
        RequestError::Io(Arc::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("response body is not valid UTF-8: {error}"),
        )))
    })
}

fn response_too_large_error() -> RequestError {
    RequestError::Io(Arc::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        format!("response body exceeds {MAX_RESPONSE_BYTES} bytes"),
    )))
}

/// Appends one streamed chunk, rejecting the response as soon as the
/// running total would exceed [`MAX_RESPONSE_BYTES`] instead of
/// materializing an unbounded body first.
fn append_response_chunk(bytes: &mut Vec<u8>, chunk: &[u8]) -> ResponseResult<()> {
    append_response_chunk_limited(bytes, chunk, MAX_RESPONSE_BYTES)
}

fn append_response_chunk_limited(
    bytes: &mut Vec<u8>,
    chunk: &[u8],
    max_bytes: usize,
) -> ResponseResult<()> {
    if chunk.len() > max_bytes.saturating_sub(bytes.len()) {
        return Err(response_too_large_error());
    }
    bytes.extend_from_slice(chunk);
    Ok(())
}

fn deserialize_response<T>(text: String) -> Result<T, RequestError>
where
    T: DeserializeOwned + 'static,
{
    stacker::maybe_grow(
        RESPONSE_DESERIALIZATION_RED_ZONE,
        RESPONSE_DESERIALIZATION_STACK_SIZE,
        || deserialize_response_impl(text),
    )
}

fn deserialize_response_impl<T>(text: String) -> Result<T, RequestError>
where
    T: DeserializeOwned + 'static,
{
    deserialize_response_body::<T>(&text).map(Into::into).map_err(|source| {
        RequestError::InvalidJson { source: Arc::new(source), raw: text.into() }
    })?
}

fn deserialize_response_body<T>(text: &str) -> serde_json::Result<TelegramResponse<T>>
where
    T: DeserializeOwned + 'static,
{
    if TypeId::of::<T>() == TypeId::of::<Vec<crate::types::Update>>() {
        let response = deserialize_update_response(text)?;
        let response: Box<dyn Any> = Box::new(response);
        return Ok(*response
            .downcast::<TelegramResponse<T>>()
            .unwrap_or_else(|_| unreachable!("the response type was checked above")));
    }

    deserialize_telegram_response::<T>(text)
}

/// Parses updates separately so a malformed update does not invalidate its
/// siblings in the `getUpdates` response.
fn deserialize_update_response(
    text: &str,
) -> serde_json::Result<TelegramResponse<Vec<crate::types::Update>>> {
    use crate::types::{Update, UpdateKind};

    #[derive(Deserialize)]
    struct RawUpdateResponse<'a> {
        ok: bool,
        #[serde(borrow)]
        result: Option<&'a serde_json::value::RawValue>,
        #[serde(borrow)]
        description: Option<&'a serde_json::value::RawValue>,
        #[serde(borrow)]
        parameters: Option<&'a serde_json::value::RawValue>,
    }

    let response = serde_json::from_str::<RawUpdateResponse<'_>>(text)?;
    if !response.ok {
        let Some(description) = response.description else {
            return Err(<serde_json::Error as serde::de::Error>::custom(
                "Telegram error response is missing `description`",
            ));
        };
        let error = serde_json::from_str::<ApiError>(description.get())?;
        let parameters = response
            .parameters
            .map(|raw| serde_json::from_str::<ResponseParameters>(raw.get()))
            .transpose()?;
        return Ok(TelegramResponse::Err { ok: False, error, response_parameters: parameters });
    }

    let Some(result) = response.result else {
        return Err(<serde_json::Error as serde::de::Error>::custom(
            "Telegram success response is missing `result`",
        ));
    };
    let raw_updates = serde_json::from_str::<Vec<&serde_json::value::RawValue>>(result.get())?;
    let updates = raw_updates
        .into_iter()
        .map(|raw| match serde_json::from_str::<Update>(raw.get()) {
            Ok(update) => Ok(update),
            Err(_) => {
                // Recovery is safe only when the update has exactly one valid
                // ID. Without one, the caller cannot advance the polling
                // offset without risking loss of an update, so fail the
                // response instead of dropping or guessing an ID.
                let quarantined = QuarantinedUpdate::new(raw.to_owned())?;
                Ok(Update { id: quarantined.id(), kind: UpdateKind::Malformed(quarantined) })
            }
        })
        .collect::<serde_json::Result<Vec<_>>>()?;

    Ok(TelegramResponse::Ok { ok: True, response: updates })
}

fn deserialize_telegram_response<T>(text: &str) -> serde_json::Result<TelegramResponse<T>>
where
    T: DeserializeOwned,
{
    serde_json::from_str::<TelegramResponse<T>>(text)
}

#[cfg(test)]
mod tests {
    use cool_asserts::assert_matches;

    use crate::{
        net::request::deserialize_response,
        types::{ChatId, Message, Seconds, StoredUpdate, True, Update, UpdateId, UpdateKind},
        ApiError, RequestError,
    };

    const SMALL_THREAD_STACK_SIZE: usize = 1024 * 1024;

    #[test]
    fn response_chunks_are_capped_before_materializing_the_body() {
        use crate::net::request::append_response_chunk_limited;

        let mut bytes = Vec::new();
        append_response_chunk_limited(&mut bytes, b"ab", 4).unwrap();
        append_response_chunk_limited(&mut bytes, b"cd", 4).unwrap();
        assert_eq!(bytes, b"abcd");

        // The chunk that crosses the cap is rejected without being appended.
        assert!(matches!(
            append_response_chunk_limited(&mut bytes, b"e", 4),
            Err(RequestError::Io(_))
        ));
        assert_eq!(bytes, b"abcd");

        let mut empty = Vec::new();
        assert!(append_response_chunk_limited(&mut empty, b"toolong", 4).is_err());
        assert!(empty.is_empty());
    }

    #[test]
    fn smoke_ok() {
        let json = r#"{"ok":true,"result":true}"#.to_owned();

        let res = deserialize_response::<True>(json);
        assert_matches!(res, Ok(True));
    }

    #[test]
    fn smoke_err() {
        let json =
            r#"{"ok":false,"description":"Forbidden: bot was blocked by the user"}"#.to_owned();

        let res = deserialize_response::<True>(json);
        assert_matches!(res, Err(RequestError::Api(ApiError::BotBlocked)));
    }

    #[test]
    fn migrate() {
        let json = r#"{"ok":false,"description":"this string is ignored","parameters":{"migrate_to_chat_id":123456}}"#.to_owned();

        let res = deserialize_response::<True>(json);
        assert_matches!(res, Err(RequestError::MigrateToChatId(ChatId(123456))));
    }

    #[test]
    fn retry_after() {
        let json = r#"{"ok":false,"description":"this string is ignored","parameters":{"retry_after":123456}}"#.to_owned();

        let res = deserialize_response::<True>(json);
        assert_matches!(res, Err(RequestError::RetryAfter(duration)) if duration == Seconds::from_seconds(123456));
    }

    #[test]
    fn update_ok() {
        let json = r#"{
            "ok":true,
            "result":[
                {
                    "update_id":0,
                    "poll_answer":{
                        "poll_id":"POLL_ID",
                        "user": {"id":42,"is_bot":false,"first_name":"blah"},
                        "option_ids": []
                    }
                }
            ]
        }"#
        .to_owned();

        let res = deserialize_response::<Vec<Update>>(json).unwrap();
        assert_matches!(res, [Update { id: UpdateId(0), kind: UpdateKind::PollAnswer(_) }]);
    }

    #[test]
    fn update_request_errors_keep_telegram_error_mapping() {
        let json = r#"{
            "ok":false,
            "result":{"ignored_even_when_not_an_array":[1,true]},
            "description":"this string is ignored",
            "parameters":{"migrate_to_chat_id":123456}
        }"#
        .to_owned();

        assert_matches!(
            deserialize_response::<Vec<Update>>(json),
            Err(RequestError::MigrateToChatId(ChatId(123456)))
        );
    }

    #[test]
    fn update_success_ignores_error_only_fields() {
        for json in [
            r#"{"ok":true,"result":[],"description":123}"#,
            r#"{"ok":true,"result":[],"parameters":false}"#,
            r#"{"ok":true,"result":[],"description":123,"parameters":false}"#,
        ] {
            assert!(
                deserialize_response::<Vec<Update>>(json.to_owned()).is_ok(),
                "success responses must ignore error-only fields: {json}"
            );
        }
    }

    #[test]
    fn update_error_still_validates_error_only_fields() {
        let json = r#"{"ok":false,"description":123,"parameters":false}"#;
        assert!(matches!(
            deserialize_response::<Vec<Update>>(json.to_owned()),
            Err(RequestError::InvalidJson { .. })
        ));
    }

    /// Check that `get_updates` can work with malformed updates.
    #[test]
    fn update_err() {
        let json = r#"{
            "ok":true,
            "result":[
                {
                    "update_id":0,
                    "poll_answer":{
                        "poll_id":"POLL_ID",
                        "user": {"id":42,"is_bot":false,"first_name":"blah"},
                        "option_ids": []
                    }
                },
                {
                    "update_id":1,
                    "something unknown to us":17
                },
                {
                    "update_id":2,
                    "poll_answer":{
                        "poll_id":"POLL_ID",
                        "user": {"id":42,"is_bot":false,"first_name":"blah"},
                        "option_ids": [3, 4, 8]
                    }
                },
                {
                    "update_id":3,
                    "message":{"some fields are missing":true}
                }
            ]
        }"#
        .to_owned();

        let res = deserialize_response::<Vec<Update>>(json).unwrap();
        assert_matches!(
            res,
            [Update { id: UpdateId(0), kind: UpdateKind::PollAnswer(_) }, Update { id: UpdateId(1), kind: UpdateKind::Error(v) } if v.is_object(), Update { id: UpdateId(2), kind: UpdateKind::PollAnswer(_) }, Update { id: UpdateId(3), kind: UpdateKind::Error(v) } if v.is_object()]
        );
    }

    #[test]
    fn duplicate_key_in_one_update_does_not_invalidate_its_batch() {
        let json = r#"{
            "ok":true,
            "result":[
                {
                    "update_id":0,
                    "poll_answer":{
                        "poll_id":"POLL_ID",
                        "user":{"id":42,"is_bot":false,"first_name":"blah"},
                        "option_ids":[]
                    }
                },
                {
                    "update_id":1,
                    "message":{
                        "message_id":7,
                        "date":1700000000,
                        "chat":{"id":42,"type":"private"},
                        "text":"first",
                        "text":"second"
                    }
                },
                {
                    "update_id":2,
                    "poll_answer":{
                        "poll_id":"POLL_ID",
                        "user":{"id":42,"is_bot":false,"first_name":"blah"},
                        "option_ids":[]
                    }
                }
            ]
        }"#
        .to_owned();

        let updates = deserialize_response::<Vec<Update>>(json).unwrap();
        let [first, malformed, last] = updates.as_slice() else {
            panic!("a malformed update must not discard its batch siblings");
        };
        assert_eq!(first.id, UpdateId(0));
        assert!(matches!(&first.kind, UpdateKind::PollAnswer(_)));
        assert_eq!(malformed.id, UpdateId(1));
        assert!(matches!(
            &malformed.kind,
            UpdateKind::Malformed(raw)
                if raw.raw().contains(r#""text":"first""#)
                    && raw.raw().contains(r#""text":"second""#)
        ));
        let debug = format!("{malformed:?}");
        assert!(!debug.contains("first"));
        assert!(!debug.contains("second"));
        assert_eq!(last.id, UpdateId(2));
        assert!(matches!(&last.kind, UpdateKind::PollAnswer(_)));

        let stored = StoredUpdate::try_from_update(malformed.clone()).unwrap();
        let value = serde_json::to_value(&stored).unwrap();
        assert_eq!(value["format"], "teloxide.stored-update");
        assert_eq!(value["kind"], "quarantined");
        assert_eq!(
            value["raw"].as_str(),
            Some(match &malformed.kind {
                UpdateKind::Malformed(raw) => raw.raw(),
                _ => unreachable!("the test update was verified as malformed above"),
            })
        );
        let jsonb_roundtrip = serde_json::to_string(&value).unwrap();
        let value = serde_json::from_str::<serde_json::Value>(&jsonb_roundtrip).unwrap();
        let replayed = serde_json::from_value::<StoredUpdate>(value).unwrap().into_update();
        assert_eq!(replayed, *malformed);
        assert!(matches!(replayed.kind, UpdateKind::Malformed(_)));
        assert!(serde_json::to_string(malformed).is_err());
    }

    #[test]
    fn update_batch_fails_closed_when_an_item_has_no_trustworthy_id() {
        for invalid_update in [
            "null",
            r#"{"future_update":{}}"#,
            r#"{"update_id":"7","future_update":{}}"#,
            r#"{"update_id":7,"update_id":700000,"future_update":{}}"#,
            r#"{"update_id":7,"\u0075pdate_id":700000,"future_update":{}}"#,
        ] {
            let result = format!(
                r#"[{{"update_id":1,"future_update":{{}}}},{invalid_update},{{"update_id":3,"future_update":{{}}}}]"#
            );
            assert!(
                matches!(
                    deserialize_response::<Vec<Update>>(response_json(result)),
                    Err(RequestError::InvalidJson { .. })
                ),
                "must not recover an item without a unique valid ID: {invalid_update}"
            );
        }
    }

    #[test]
    fn update_batch_recovers_payloads_without_normalizing_large_numbers() {
        let raw_update = r#"{"update_id":7,"message":{"message_id":1e1000000,"message_id":1}}"#;
        let updates =
            deserialize_response::<Vec<Update>>(response_json(format!("[{raw_update}]"))).unwrap();
        let [update] = updates.as_slice() else {
            panic!("expected exactly one quarantined update");
        };
        assert!(matches!(
            &update.kind,
            UpdateKind::Malformed(value) if value.raw() == raw_update
        ));
    }

    #[test]
    fn malformed_update_roundtrips_without_duplicate_update_id() {
        let json = r#"{
            "ok":true,
            "result":[
                {
                    "update_id":3,
                    "message":{"some fields are missing":true}
                }
            ]
        }"#
        .to_owned();

        let updates = deserialize_response::<Vec<Update>>(json).unwrap();
        let [update] = updates.as_slice() else {
            panic!("expected exactly one update");
        };
        assert!(matches!(&update.kind, UpdateKind::Error(_)));

        let encoded = serde_json::to_string(update).unwrap();
        assert_eq!(encoded.matches("\"update_id\"").count(), 1);
        assert_eq!(serde_json::from_str::<Update>(&encoded).unwrap(), *update);
    }

    #[test]
    fn message_without_reply_deserializes() {
        let res = deserialize_response::<Message>(response_json(message_without_reply_json()));
        assert_matches!(res, Ok(message) if message.reply_to_message().is_none());
    }

    /// Regression test for <https://github.com/teloxide/teloxide/issues/1189>.
    #[test]
    fn message_with_dice_reply_deserializes() {
        let res = deserialize_response::<Message>(response_json(issue_1189_message_json()));
        assert_matches!(res, Ok(message) if message.reply_to_message().is_some());
    }

    /// Regression test for <https://github.com/teloxide/teloxide/issues/1189>.
    #[test]
    fn response_deserialization_grows_small_thread_stack() {
        let json = response_json(issue_1189_message_json());

        std::thread::Builder::new()
            .stack_size(SMALL_THREAD_STACK_SIZE)
            .spawn(move || {
                let message = deserialize_response::<Message>(json).unwrap();
                assert!(message.reply_to_message().is_some());
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn deeply_nested_reply_message_does_not_overflow_stack() {
        let json = response_json(deeply_nested_reply_message_json(256));

        let res = std::thread::Builder::new()
            .stack_size(SMALL_THREAD_STACK_SIZE)
            .spawn(move || deserialize_response::<Message>(json))
            .unwrap()
            .join()
            .unwrap();

        assert_matches!(res, Err(RequestError::InvalidJson { .. }));
    }

    fn response_json(result: String) -> String {
        format!(r#"{{"ok":true,"result":{result}}}"#)
    }

    fn message_without_reply_json() -> String {
        r#"{
            "message_id": 12,
            "from": {
                "id": 42,
                "is_bot": false,
                "first_name": "mks",
                "last_name": "div",
                "username": "myusername",
                "language_code": "en"
            },
            "chat": {
                "id": 42,
                "first_name": "mks",
                "last_name": "div",
                "username": "myusername",
                "type": "private"
            },
            "date": 1729746850,
            "text": "kl"
        }"#
        .to_owned()
    }

    fn issue_1189_message_json() -> String {
        r#"{
            "message_id": 12,
            "from": {
                "id": 42,
                "is_bot": false,
                "first_name": "mks",
                "last_name": "div",
                "username": "myusername",
                "language_code": "en"
            },
            "chat": {
                "id": 42,
                "first_name": "mks",
                "last_name": "div",
                "username": "myusername",
                "type": "private"
            },
            "date": 1729746850,
            "reply_to_message": {
                "message_id": 11,
                "from": {
                    "id": 7,
                    "is_bot": true,
                    "first_name": "brokenapi",
                    "username": "botusername"
                },
                "chat": {
                    "id": 42,
                    "first_name": "mks",
                    "last_name": "div",
                    "username": "myusername",
                    "type": "private"
                },
                "date": 1729746843,
                "dice": {
                    "emoji": "\ud83c\udfb2",
                    "value": 3
                }
            },
            "text": "kl"
        }"#
        .to_owned()
    }

    fn deeply_nested_reply_message_json(depth: usize) -> String {
        let mut json = String::new();

        for id in 0..depth {
            json.push_str(&format!(
                r#"{{"message_id":{id},"chat":{{"id":42,"first_name":"mks","type":"private"}},"date":1729746850,"reply_to_message":"#
            ));
        }

        json.push_str(
            r#"{"message_id":999,"chat":{"id":42,"first_name":"mks","type":"private"},"date":1729746850,"text":"leaf"}"#,
        );

        for _ in 0..depth {
            json.push_str(r#","text":"reply"}"#);
        }

        json
    }
}
