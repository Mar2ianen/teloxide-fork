# Teloxide Workers starter

Minimal production-shaped Cloudflare Worker for a Teloxide bot:
Telegram webhook -> webhook-secret check (required, fail-closed) ->
Durable Object receipt (idempotent acceptance per `update_id` for
single-update deliveries, survives restarts) ->
finite Dispatcher listener inside a per-request `LocalSet` ->
Bot API replies via host Fetch. The handler replies `pong` to any
message and answers callback queries; replace `send_pong` in
`src/webhook.rs` with your own endpoint logic.

`WEBHOOK_SECRET` is **required**: if it is unset or empty, every
delivery is rejected with 503 before the body is read or a receipt is
claimed. Register the same secret with Telegram via `setWebhook`
(`secret_token=...`); omitting the secret therefore rejects all
webhooks rather than letting them through unauthenticated.

Full compatibility matrix, profiles and migration guide:
[`docs/cloudflare-workers.md`](../docs/cloudflare-workers.md)
(Russian: [`docs/cloudflare-workers.ru.md`](../docs/cloudflare-workers.ru.md)).

## Build and probe locally

Prerequisite: the pinned Cloudflare tooling from the experiment
(`experiments/cloudflare-tokio/setup-workers.sh` materializes
workers-rs `204bdca`, patched Tokio/Mio/Reqwest and wasm-bindgen
0.2.130, and builds `worker-build`):

From the repository root:

```sh
cd experiments/cloudflare-tokio && bash setup-workers.sh
cd ../..
bash workers-starter/build-starter.sh        # -> workers-starter/build/index.js
npm ci --ignore-scripts --no-audit --no-fund \
  --prefix experiments/cloudflare-tokio  # only if the experiment above has no node_modules yet
mkdir -p workers-starter/target/tmp
MINIFLARE_ROOT=$PWD/experiments/cloudflare-tokio \
  TMPDIR=$PWD/workers-starter/target/tmp \
  node workers-starter/probe-starter.cjs workers-starter/build/index.js
```

`MINIFLARE_ROOT` must point at the experiment directory (Miniflare is
loaded from there), and `TMPDIR` must point at an existing directory
(the probe creates its persistence dir inside it) that is not a
quota-limited `/tmp` on this machine (workerd SQLite persistence
fails there); the probe asserts: wrong webhook secret -> 401, missing
webhook secret -> 503, batch body -> 400, unknown path -> 404, first
delivery dispatches exactly one `sendMessage`, redelivery is
acknowledged as duplicate, two concurrent identical deliveries
dispatch exactly once, a dispatch failure after the receipt is
claimed (failing `sendMessage`) returns 502 and its redelivery reads
as duplicate with no second send, and the receipt still deduplicates
after a workerd restart.

## Configure and deploy

```sh
cd workers-starter        # wrangler reads wrangler.toml from here, not the repo root
npx wrangler deploy --dry-run   # optional bundle check (no login needed)
npx wrangler secret put TELEGRAM_BOT_TOKEN
npx wrangler secret put WEBHOOK_SECRET
npx wrangler deploy
cd ..
curl "https://api.telegram.org/bot<TOKEN>/setWebhook" \
  -d "url=https://<your-worker>.workers.dev/webhook" \
  -d "secret_token=<WEBHOOK_SECRET>"
curl "https://api.telegram.org/bot<TOKEN>/getWebhookInfo"
```

Rollback: `wrangler rollback` (versions are retained per
Cloudflare's version-retention limits). The Durable Object
`ReceiptStore` migration (`new_sqlite_classes`) must be applied
before the Worker version that references the binding.

## Notes

- Only `POST /webhook` is served; everything else is 404. The
  experiment's `/probe/*` fixture routes are not shipped in the
  starter (they remain in `experiments/cloudflare-tokio`).
- The starter contract is single-update deliveries: Telegram sends
  one update per webhook delivery, and batch bodies (more than one
  update) are rejected with 400 at the webhook layer. A missing
  `TELEGRAM_BOT_TOKEN` is a 503 checked *before* the receipt is
  claimed, so a config error never burns a receipt.
- Receipts are claimed before dispatch: if dispatch fails after a
  receipt is claimed, the starter returns 502 and Telegram retries
  read as duplicates. Surface failures via logs/Queues in production
  rather than re-dispatching blindly. The DO receipt response is
  typed (`ReceiptResponse { duplicate: bool }`,
  `deny_unknown_fields`): shape violations return 502 before dispatch,
  but if the DO already inserted the receipt, the update is still
  consumed (the 502 signals that loss) — the protocol relies on this
  starter's own DO code returning exactly `{"duplicate": bool}`.
- Receipts are never pruned by the starter: every accepted
  `update_id` stays as a row in the single global `ReceiptStore`
  Durable Object (a single hot object for all traffic). A production
  deployment needs a pruning/retention policy (e.g. DO alarms deleting
  receipts older than Telegram's retry window) before this grows
  unbounded.
- Only memory/file-id/URL uploads are supported on this path;
  filesystem-path and reader uploads fail with `Unsupported` before
  any HTTP call.
