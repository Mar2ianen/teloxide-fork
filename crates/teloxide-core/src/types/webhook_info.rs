use std::net::IpAddr;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::types::AllowedUpdate;

/// A webhook update tag reported by Telegram, including future tags.
///
/// This type is for responses and persistence. Outgoing requests keep the
/// strict [`AllowedUpdate`] enum.
///
/// ```compile_fail,E0308
/// use teloxide_core::types::{AllowedUpdate, WebhookInfo};
/// fn old(info: WebhookInfo) -> Option<Vec<AllowedUpdate>> { info.allowed_updates }
/// ```
/// ```
/// use teloxide_core::types::{AllowedUpdate, WebhookInfo};
/// fn migrated(info: &WebhookInfo) -> Option<Vec<AllowedUpdate>> {
///     info.allowed_updates.as_ref()?.iter().map(|tag| tag.known()).collect()
/// }
/// ```
/// Outgoing payloads still require the strict type:
///
/// ```compile_fail,E0271
/// use teloxide_core::{payloads::{SetWebhook, SetWebhookSetters}, types::ReportedUpdate};
/// fn cannot_send_reported(webhook: SetWebhook, tag: ReportedUpdate) {
///     let _ = webhook.allowed_updates([tag]);
/// }
/// ```
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(with = "String"))]
#[serde(transparent)]
pub struct ReportedUpdate(String);

impl ReportedUpdate {
    /// Returns the tag exactly as it appeared in the response.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Converts the tag only if this version knows its outgoing update type.
    /// For an entire subscription, collect into `Option<Vec<_>>` rather than
    /// silently dropping tags and possibly turning a list into the empty
    /// request allowlist.
    pub fn known(&self) -> Option<AllowedUpdate> {
        use serde::de::value::{Error, StrDeserializer};

        AllowedUpdate::deserialize(StrDeserializer::<Error>::new(self.as_str())).ok()
    }
}

/// Contains information about the current status of a webhook.
///
/// [The official docs](https://core.telegram.org/bots/api#webhookinfo).
#[serde_with::skip_serializing_none]
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct WebhookInfo {
    /// Webhook URL, `None` if webhook is not set up.
    ///
    /// The field is required by the Bot API: a bot without a webhook reports an
    /// empty string, so `None` still has to be serialized.
    #[serde(with = "crate::types::option_url_from_string")]
    #[serialize_always]
    #[cfg_attr(test, schemars(with = "String"))] // Lack of Option is on purpose
    pub url: Option<reqwest::Url>,

    /// `true`, if a custom certificate was provided for webhook certificate
    /// checks.
    pub has_custom_certificate: bool,

    /// Number of updates awaiting delivery.
    pub pending_update_count: u32,

    /// Currently used webhook IP address.
    pub ip_address: Option<IpAddr>,

    /// Time of the most recent error that happened when trying to
    /// deliver an update via webhook.
    #[serde(default, with = "crate::types::serde_opt_date_from_unix_timestamp")]
    #[cfg_attr(test, schemars(with = "Option<i64>"))]
    pub last_error_date: Option<DateTime<Utc>>,

    /// Error message in human-readable format for the most recent error that
    /// happened when trying to deliver an update via webhook.
    pub last_error_message: Option<String>,

    /// Time of the most recent error that happened when trying to synchronize
    /// available updates with Telegram data-centers.
    #[serde(default, with = "crate::types::serde_opt_date_from_unix_timestamp")]
    #[cfg_attr(test, schemars(with = "Option<i64>"))]
    pub last_synchronization_error_date: Option<DateTime<Utc>>,

    /// Maximum allowed number of simultaneous HTTPS connections to the webhook
    /// for update delivery.
    pub max_connections: Option<u32>,

    /// A list of update types the bot is subscribed to. Defaults to all update
    /// types.
    pub allowed_updates: Option<Vec<ReportedUpdate>>,
}

// Regression test for <https://github.com/teloxide/teloxide-core/pull/166>
#[test]
fn empty_url() {
    let json = r#"{"url":"","has_custom_certificate":false,"pending_update_count":0,"allowed_updates":["message"]}"#;
    let actual: WebhookInfo = serde_json::from_str(json).unwrap();
    let expected = WebhookInfo {
        url: None,
        has_custom_certificate: false,
        pending_update_count: 0,
        ip_address: None,
        last_error_date: None,
        last_error_message: None,
        last_synchronization_error_date: None,
        max_connections: None,
        allowed_updates: Some(vec![ReportedUpdate("message".into())]),
    };

    assert_eq!(actual, expected);

    let json = r#"{"ok":true,"result":{"url":"","has_custom_certificate":false,"pending_update_count":0,"allowed_updates":["message"]}}"#;
    serde_json::from_str::<crate::net::TelegramResponse<WebhookInfo>>(json).unwrap();
}

#[cfg(test)]
fn no_webhook() -> WebhookInfo {
    WebhookInfo {
        url: None,
        has_custom_certificate: false,
        pending_update_count: 0,
        ip_address: None,
        last_error_date: None,
        last_error_message: None,
        last_synchronization_error_date: None,
        max_connections: None,
        allowed_updates: None,
    }
}

#[test]
fn no_webhook_serializes_the_required_empty_url() {
    let info = no_webhook();
    let json = serde_json::to_value(&info).unwrap();

    assert_eq!(json["url"], "");
    assert_eq!(
        json,
        serde_json::json!({
            "url": "",
            "has_custom_certificate": false,
            "pending_update_count": 0
        })
    );

    let decoded: WebhookInfo = serde_json::from_value(json).unwrap();
    assert_eq!(decoded, info);
}

#[test]
fn nonempty_url_round_trips_unchanged() {
    let info = WebhookInfo {
        url: Some("https://example.com/hook?secret=1".parse().unwrap()),
        ..no_webhook()
    };
    let json = serde_json::to_value(&info).unwrap();

    assert_eq!(json["url"], "https://example.com/hook?secret=1");
    assert_eq!(serde_json::from_value::<WebhookInfo>(json).unwrap(), info);
}

#[test]
fn response_envelope_round_trips_a_bot_without_a_webhook() {
    let json = r#"{"ok":true,"result":{"url":"","has_custom_certificate":false,"pending_update_count":0}}"#;
    let response = serde_json::from_str::<crate::net::TelegramResponse<WebhookInfo>>(json).unwrap();
    let crate::net::TelegramResponse::Ok { response, .. } = response else {
        panic!("expected an Ok response")
    };

    let encoded = serde_json::to_value(&response).unwrap();
    assert_eq!(encoded["url"], "");

    let envelope = serde_json::json!({"ok": true, "result": encoded});
    let decoded = serde_json::from_value::<crate::net::TelegramResponse<WebhookInfo>>(envelope)
        .unwrap_or_else(|error| panic!("re-decoded envelope: {error}"));
    let crate::net::TelegramResponse::Ok { response: decoded, .. } = decoded else {
        panic!("expected an Ok response")
    };
    assert_eq!(decoded, response);
}

#[test]
fn future_webhook_tags_survive_storage_but_cannot_become_request_tags() {
    let source = r#"{"url":"","has_custom_certificate":false,"pending_update_count":0,"allowed_updates":["message","future_update","guest_message"]}"#;
    let info: WebhookInfo = serde_json::from_str(source).unwrap();
    let tags = info.allowed_updates.as_ref().unwrap();
    assert_eq!(
        tags.iter().map(ReportedUpdate::as_str).collect::<Vec<_>>(),
        ["message", "future_update", "guest_message"],
    );
    assert_eq!(tags[0].known(), Some(AllowedUpdate::Message));
    assert_eq!(tags[2].known(), Some(AllowedUpdate::GuestMessage));
    assert_eq!(tags.iter().map(ReportedUpdate::known).collect::<Option<Vec<_>>>(), None);
    assert_eq!(serde_json::to_string(&info).unwrap(), source);
    let ron = ron::to_string(&info).unwrap();
    // Existing URL handling writes a mandatory bare string and reads via
    // Option<String>. RON imports opt in to implicit Some for that field.
    let importer =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    assert_eq!(importer.from_str::<WebhookInfo>(&ron).unwrap(), info);
    assert!(serde_json::from_str::<AllowedUpdate>(r#""future_update""#).is_err());
}

#[test]
fn old_webhook_ron_tags_require_explicit_string_migration() {
    let old = ron::to_string(&vec![AllowedUpdate::Message]).unwrap();
    assert_eq!(old, "[message]");
    assert!(ron::from_str::<Vec<ReportedUpdate>>(&old).is_err());
    let migrated: Vec<ReportedUpdate> = ron::from_str(r#"["message"]"#).unwrap();
    assert_eq!(migrated[0].known(), Some(AllowedUpdate::Message));
}
