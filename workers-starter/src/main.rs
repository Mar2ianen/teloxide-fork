//! Routing: only `POST /webhook` is served. Probe routes live in the
//! experiment fixture (`experiments/cloudflare-tokio`), not in this
//! deployable starter.
mod webhook;

use worker::{event, Context, Env, Method, Request, Response, Result};

fn main() {}

#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    match (req.method(), req.path().as_str()) {
        (Method::Post, "/webhook") => webhook::exercise(req, env).await,
        _ => Response::error("not found", 404),
    }
}
