//! Network-specific API.

#[cfg(not(target_family = "wasm"))]
use std::time::Duration;

#[cfg(not(target_family = "wasm"))]
pub use self::download::stream_local_file;
pub use self::download::{download_file, download_file_stream, Download};

pub(crate) use self::{
    request::{request_json, request_multipart},
    telegram_response::TelegramResponse,
};

mod download;
mod request;
mod telegram_response;

/// The default Telegram API URL.
pub const TELEGRAM_API_URL: &str = "https://api.telegram.org";

/// Constructs a network client from the `TELOXIDE_PROXY` environmental
/// variable.
///
/// This function passes the value of `TELOXIDE_PROXY` into
/// [`reqwest::Proxy::all`], if it exists, otherwise returns the default
/// client.
///
/// ## Note
///
/// The created client will have safe settings, meaning that it will be able to
/// work in long time durations, see the [issue 223].
///
/// [`reqwest::Proxy::all`]: https://docs.rs/reqwest/latest/reqwest/struct.Proxy.html#method.all
/// [issue 223]: https://github.com/teloxide/teloxide/issues/223
///
/// ## Panics
///
/// If `TELOXIDE_PROXY` exists, but isn't correct url.
#[cfg(not(target_family = "wasm"))]
#[must_use]
pub fn client_from_env() -> reqwest::Client {
    use reqwest::Proxy;

    const TELOXIDE_PROXY: &str = "TELOXIDE_PROXY";

    let builder = default_reqwest_settings();

    match std::env::var(TELOXIDE_PROXY).ok() {
        Some(proxy) => builder.proxy(Proxy::all(proxy).expect("reqwest::Proxy creation failed")),
        None => builder,
    }
    .build()
    .expect("creating reqwest::Client")
}

/// Constructs a bare client on wasm targets. Proxy behavior is provided by
/// the host (Worker Fetch), not TELOXIDE_PROXY; on wasm32-unknown-unknown
/// there is no HTTP backend at all and building/using this client is
/// unsupported at runtime.
#[cfg(target_family = "wasm")]
#[must_use]
pub fn client_from_env() -> reqwest::Client {
    default_reqwest_settings().build().expect("creating reqwest::Client")
}

/// Returns a reqwest client builder with default settings.
///
/// Client built from default settings is supposed to work over long time
/// durations, see the [issue 223].
///
/// The current settings are:
///  - A connection timeout of 5 seconds.
///  - A timeout of 17 seconds.
///  - `tcp_nodelay` is on.
///
/// ## Notes
///
/// 1. The settings may change in the future.
/// 2. If you are using the polling mechanism to get updates, the timeout
///    configured in the client should be bigger than the polling timeout.
/// 3. If you alter the current settings listed above, your bot will not be
///    guaranteed to work over long time durations.
///
/// [issue 223]: https://github.com/teloxide/teloxide/issues/223
#[cfg(not(target_family = "wasm"))]
pub fn default_reqwest_settings() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(17))
        .tcp_nodelay(true)
}

/// Creates a bare client builder for wasm targets. The timeout is set on
/// each request on Emscripten+workers (see `with_default_timeout`).
/// Builder-only settings (timeouts, tcp_nodelay, proxies) are not
/// honored by the host Fetch backend.
#[cfg(target_family = "wasm")]
pub fn default_reqwest_settings() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
}

/// Use the same timeout as the native default for Emscripten Fetch requests.
fn with_default_timeout(builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    #[cfg(all(target_os = "emscripten", feature = "workers"))]
    let builder = builder.timeout(std::time::Duration::from_secs(17));
    builder
}

/// Creates URL for making HTTPS requests. See the [Telegram documentation].
///
/// [Telegram documentation]: https://core.telegram.org/bots/api#making-requests
fn method_url(base: reqwest::Url, token: &str, method_name: &str) -> reqwest::Url {
    let mut url = base;
    {
        // `Bot::set_api_url` rejects cannot-be-a-base URLs at configuration
        // time, so this expect guards a documented invariant.
        let mut segments = url.path_segments_mut().expect("API URL must be a base URL");
        segments.pop_if_empty();
        segments.push(&format!("bot{token}"));
        segments.push(method_name);
    }
    url
}

/// Creates URL for downloading a file. See the [Telegram documentation].
///
/// [Telegram documentation]: https://core.telegram.org/bots/api#file
fn file_url(base: reqwest::Url, token: &str, file_path: &str) -> reqwest::Url {
    let mut url = base;
    {
        // See `method_url`: cannot-be-a-base URLs are rejected in
        // `Bot::set_api_url`.
        let mut segments = url.path_segments_mut().expect("API URL must be a base URL");
        segments.pop_if_empty();
        segments.push("file");
        segments.push(&format!("bot{token}"));
        // A Bot API file path is relative and slash-separated. Preserve its
        // directory separators while escaping each path component separately.
        for segment in file_path.split('/') {
            segments.push(segment);
        }
    }
    url
}

#[cfg(test)]
mod tests {
    use crate::net::*;

    #[test]
    fn method_url_test() {
        let url = method_url(
            reqwest::Url::parse(TELEGRAM_API_URL).unwrap(),
            "535362388:AAF7-g0gYncWnm5IyfZlpPRqRRv6kNAGlao",
            "methodName",
        );

        assert_eq!(
            url.as_str(),
            "https://api.telegram.org/bot535362388:AAF7-g0gYncWnm5IyfZlpPRqRRv6kNAGlao/methodName"
        );
    }

    #[test]
    fn method_url_with_custom_url_test() {
        let url = method_url(
            reqwest::Url::parse("https://example.com/telegram").unwrap(),
            "535362388:AAF7-g0gYncWnm5IyfZlpPRqRRv6kNAGlao",
            "methodName",
        );

        assert_eq!(
	    url.as_str(),
	    "https://example.com/telegram/bot535362388:AAF7-g0gYncWnm5IyfZlpPRqRRv6kNAGlao/methodName"
	);
    }

    #[test]
    fn file_url_test() {
        let url = file_url(
            reqwest::Url::parse(TELEGRAM_API_URL).unwrap(),
            "535362388:AAF7-g0gYncWnm5IyfZlpPRqRRv6kNAGlao",
            "AgADAgADyqoxG2g8aEsu_KjjVsGF4-zetw8ABAEAAwIAA20AA_8QAwABFgQ",
        );

        assert_eq!(
            url.as_str(),
            "https://api.telegram.org/file/bot535362388:AAF7-g0gYncWnm5IyfZlpPRqRRv6kNAGlao/AgADAgADyqoxG2g8aEsu_KjjVsGF4-zetw8ABAEAAwIAA20AA_8QAwABFgQ"
        );
    }

    #[test]
    fn file_url_with_custom_url_test() {
        let url = file_url(
            reqwest::Url::parse("https://example.com/telegram").unwrap(),
            "535362388:AAF7-g0gYncWnm5IyfZlpPRqRRv6kNAGlao",
            "AgADAgADyqoxG2g8aEsu_KjjVsGF4-zetw8ABAEAAwIAA20AA_8QAwABFgQ",
        );

        assert_eq!(
	    url.as_str(),
	    "https://example.com/telegram/file/bot535362388:AAF7-g0gYncWnm5IyfZlpPRqRRv6kNAGlao/AgADAgADyqoxG2g8aEsu_KjjVsGF4-zetw8ABAEAAwIAA20AA_8QAwABFgQ"
	);
    }
    #[test]
    fn api_base_path_treats_a_final_slash_as_a_separator() {
        for (base_path, prefix) in [
            ("/", ""),
            ("/telegram", "/telegram"),
            ("/telegram/", "/telegram"),
            ("/gateway//telegram/", "/gateway//telegram"),
        ] {
            let base = reqwest::Url::parse(&format!("https://example.com{base_path}")).unwrap();
            assert_eq!(
                method_url(base.clone(), "fixture-token", "getMe").path(),
                format!("{prefix}/botfixture-token/getMe"),
                "{base_path}"
            );
            assert_eq!(
                file_url(base, "fixture-token", "photos/my photo.jpg").path(),
                format!("{prefix}/file/botfixture-token/photos/my%20photo.jpg"),
                "{base_path}"
            );
        }
    }

    #[test]
    fn file_url_preserves_nested_path_segments() {
        // Ordinary nested file paths keep their separators (previously the
        // whole path was one segment and `/` encoded to `%2F`).
        let url = file_url(
            reqwest::Url::parse(TELEGRAM_API_URL).unwrap(),
            "TOKEN",
            "documents/file_1.pdf",
        );
        assert_eq!(url.as_str(), "https://api.telegram.org/file/botTOKEN/documents/file_1.pdf");

        // Custom base path prefix + per-segment escaping of ordinary
        // characters (space) in nested segments.
        let url = file_url(
            reqwest::Url::parse("https://example.com/telegram").unwrap(),
            "TOKEN",
            "photos/my photo.jpg",
        );
        assert_eq!(
            url.as_str(),
            "https://example.com/telegram/file/botTOKEN/photos/my%20photo.jpg"
        );

        // Deeper nesting.
        let url = file_url(reqwest::Url::parse(TELEGRAM_API_URL).unwrap(), "TOKEN", "a/b/c/d.bin");
        assert_eq!(url.path(), "/file/botTOKEN/a/b/c/d.bin");
    }
}
