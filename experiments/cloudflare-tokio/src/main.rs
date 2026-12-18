//! Runtime and routing control, not a Telegram SDK or a production webhook.
mod bot_probe;
mod components_probe;
mod durable_storage_contract;
mod fetch_probe;
mod lease_probe;
mod runtime;
mod sqlite_probe;

use std::{net::Ipv4Addr, ops::ControlFlow, time::Duration};

use teloxide::dptree;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};
use worker::{event, Context, Env, Error, Fetch, Method, Request, Response, Result, Url};

fn main() {}

#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    match (req.method(), req.path().as_str()) {
        (Method::Get, "/probe/runtime") => {
            let started = worker::js_sys::Date::now();
            let evidence =
                runtime::exercise().await.map_err(|error| Error::RustError(error.to_string()))?;
            Response::from_json(&serde_json::json!({
                "runtime": evidence,
                "handler_ms": worker::js_sys::Date::now() - started,
            }))
        }
        (Method::Get, "/probe/leases") => lease_probe::exercise().await,
        (Method::Get, "/probe/dispatch") => dispatch_probe().await,
        (Method::Get, "/probe/fetch-fixture") => fetch_probe::exercise().await,
        (Method::Post, "/probe/teloxide-fixture") => bot_probe::exercise(req, env).await,
        (Method::Get | Method::Post, "/probe/sqlite") => sqlite_probe::exercise(req, env).await,
        (Method::Get | Method::Post, path) if path.starts_with("/probe/durable-storage/") => {
            durable_storage_contract::exercise(req, &env).await
        }
        (Method::Get, "/probe/components/drafter") => components_probe::drafter().await,
        (Method::Get, "/probe/components/outbound") => components_probe::outbound().await,
        (Method::Get, "/probe/components/throttle") => components_probe::throttle().await,
        (Method::Get, "/probe/components/statistics") => components_probe::statistics().await,
        (Method::Get, "/probe/components/moderation") => components_probe::moderation().await,
        (Method::Get, "/probe/components/oauth-do") => components_probe::oauth_do(req, &env).await,
        (Method::Get, "/probe/components/axum-rmcp") => components_probe::axum_rmcp().await,
        (Method::Get, "/probe/tcp") => tcp_probe(env).await,
        (Method::Get, "/probe/https") => https_probe().await,
        _ => Response::error("Unknown probe", 404),
    }
}

#[derive(Clone)]
struct FixtureUpdate(u64);

async fn dispatch_probe() -> Result<Response> {
    let handler: dptree::Handler<'_, u64> = dptree::entry()
        .filter(|update: FixtureUpdate| update.0 > 0)
        .endpoint(|update: FixtureUpdate| async move { update.0 });
    let valid = handler.dispatch(dptree::deps![FixtureUpdate(42)]).await;
    let invalid = handler.dispatch(dptree::deps![FixtureUpdate(0)]).await;
    if !matches!(valid, ControlFlow::Break(42)) || !matches!(invalid, ControlFlow::Continue(_)) {
        return Response::error("Routing probe failed", 500);
    }
    Response::from_json(&serde_json::json!({ "handled": 42, "filtered": true }))
}

async fn tcp_probe(env: Env) -> Result<Response> {
    // A harness-owned binding opts into a fixed loopback address. The caller
    // cannot select an arbitrary address or port in the URL or body.
    let loopback = env
        .var("PROBE_LOOPBACK_PORT")
        .ok()
        .map(|value| value.to_string().parse::<u16>())
        .transpose()
        .map_err(|error| Error::RustError(error.to_string()))?;
    let result = timeout(Duration::from_secs(8), async {
        let (mut socket, hostname) = match loopback {
            Some(port) if port > 1024 => {
                (TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?, "127.0.0.1")
            }
            Some(_) => return Err(std::io::Error::other("invalid fixture port")),
            None => (TcpStream::connect(("example.com", 80)).await?, "example.com"),
        };
        let request = format!("HEAD / HTTP/1.0\r\nHost: {hostname}\r\n\r\n");
        socket.write_all(request.as_bytes()).await?;
        let mut bytes = Vec::new();
        socket.take(4096).read_to_end(&mut bytes).await?;
        Ok::<_, std::io::Error>(bytes)
    })
    .await
    .map_err(|_| Error::RustError("TCP timed out".into()))?
    .map_err(|error| Error::RustError(error.to_string()))?;
    if !result.starts_with(b"HTTP/1.") {
        return Response::error("TCP probe did not receive an HTTP response", 502);
    }
    if loopback.is_some()
        && !String::from_utf8_lossy(&result).to_ascii_lowercase().contains("x-probe: loopback")
    {
        return Response::error("Loopback fixture marker missing", 502);
    }
    Response::from_json(&serde_json::json!({ "http_reply_bytes": result.len() }))
}

async fn https_probe() -> Result<Response> {
    let started = worker::js_sys::Date::now();
    let request = || async {
        let url = Url::parse("https://example.com/")?;
        let response = Fetch::Url(url).send().await?;
        Ok::<_, Error>(response.status_code())
    };
    let (left, right) =
        timeout(Duration::from_secs(8), async { tokio::join!(request(), request()) })
            .await
            .map_err(|_| Error::RustError("HTTPS timed out".into()))?;
    let statuses = [left?, right?];
    if !statuses.iter().all(|status| (200..300).contains(status)) {
        return Response::error("HTTPS probe did not receive successful responses", 502);
    }
    Response::from_json(&serde_json::json!({
        "statuses": statuses,
        "runtime": "Workers Fetch (host TLS, not reqwest)",
        "handler_ms": worker::js_sys::Date::now() - started,
    }))
}
