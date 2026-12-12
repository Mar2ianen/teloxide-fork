//! Local round trip through Cloudflare's SQLite-backed Durable Object API.
//! This is not D1 or SQLx; only a fixture receipt, not a generic dialogue store.
use serde::{Deserialize, Serialize};
use worker::{durable_object, DurableObject, Env, Method, Request, Response, Result, State};

const KEY: &str = "-9007199254740993";
const PAYLOAD: &[u8] = &[0, 128, 255, 42];

#[durable_object(fetch)]
pub struct SqliteProbe {
    state: State,
}

#[derive(Deserialize, Serialize)]
struct Row {
    chat_key: String,
    payload_hex: String,
    revision: u32,
}

impl DurableObject for SqliteProbe {
    fn new(state: State, _env: Env) -> Self {
        Self { state }
    }

    async fn fetch(&self, req: Request) -> Result<Response> {
        let sql = self.state.storage().sql();
        // SQL bindings cross a JavaScript Number boundary; bind signed IDs as
        // text so the probe can exercise IDs outside the exact integer range.
        sql.exec(
            "CREATE TABLE IF NOT EXISTS probe (
                chat_key TEXT PRIMARY KEY NOT NULL,
                payload BLOB NOT NULL,
                revision INTEGER NOT NULL
            ) STRICT",
            None,
        )?;
        let row: Option<Row> = match req.method() {
            Method::Get => sql
                .exec(
                    "SELECT chat_key, hex(payload) AS payload_hex, revision
                     FROM probe WHERE chat_key = ?",
                    vec![KEY.into()],
                )?
                .next::<Row>()
                .next()
                .transpose()?,
            Method::Post => Some(
                sql.exec(
                    "INSERT INTO probe VALUES (?, ?, 1)
                     ON CONFLICT(chat_key) DO UPDATE SET revision = probe.revision + 1
                     RETURNING chat_key, hex(payload) AS payload_hex, revision",
                    vec![KEY.into(), PAYLOAD.to_vec().into()],
                )?
                .one()?,
            ),
            _ => return Response::error("Unknown method", 405),
        };
        Response::from_json(&row)
    }
}

pub async fn exercise(req: Request, env: Env) -> Result<Response> {
    env.durable_object("PROBE_SQLITE")?
        .get_by_name("roundtrip")?
        .fetch_with_request(req)
        .await
}

/// Persist the success marker for the actual Bot fixture in a separate object.
pub async fn store_fixture_receipt(env: &Env) -> Result<u32> {
    let request = Request::new("https://telorite-probe.invalid/receipt", Method::Post)?;
    let mut response = env.durable_object("PROBE_SQLITE")?
        .get_by_name("actual-bot-fixture")?
        .fetch_with_request(request)
        .await?;
    if response.status_code() != 200 {
        return Err(worker::Error::RustError("SQLite fixture receipt not saved".into()));
    }
    Ok(response.json::<Row>().await?.revision)
}
