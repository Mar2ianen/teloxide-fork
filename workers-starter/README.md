# Teloxide Workers starter

Minimal production-shaped Cloudflare Worker for a Teloxide bot:
Telegram webhook -> webhook-secret check -> Durable Object receipt
(idempotent acceptance per `update_id`, survives restarts) ->
finite Dispatcher listener inside a per-request `LocalSet` ->
Bot API replies via host Fetch.

Full compatibility matrix, profiles and migration guide:
[`docs/cloudflare-workers.md`](../docs/cloudflare-workers.md)
(Russian: [`docs/cloudflare-workers.ru.md`](../docs/cloudflare-workers.ru.md)).

## Build and probe locally

Prerequisite: the pinned Cloudflare tooling from the experiment
(`experiments/cloudflare-tokio/setup-workers.sh` materializes
workers-rs `204bdca`, patched Tokio/Mio/Reqwest and wasm-bindgen
0.2.130, and builds `worker-build`):

```sh
cd experiments/cloudflare-tokio && bash setup-workers.sh
cd ../../workers-starter
bash build-starter.sh        # -> build/index.js
npm ci --ignore-scripts --no-audit --no-fund \
  --prefix ../experiments/cloudflare-tokio  # only if the experiment above has no node_modules yet
MINIFLARE_ROOT=$PWD/../experiments/cloudflare-tokio \
  TMPDIR=$PWD/target/tmp node probe-starter.cjs
```

`TMPDIR` must not point at a quota-limited `/tmp` on this machine
(workerd SQLite persistence fails there); the probe asserts:
wrong webhook secret -> 401, first delivery dispatches exactly one
`sendMessage`, redelivery is acknowledged as duplicate, and the
receipt still deduplicates after a workerd restart.

## Configure and deploy

```sh
wrangler secret put TELEGRAM_BOT_TOKEN
wrangler secret put WEBHOOK_SECRET
wrangler deploy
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

- The `/probe/*` routes inherited from the experiment fixture are
  local-verification fixtures; remove them before production use.
- Receipts are claimed before dispatch: if dispatch fails after a
  receipt is claimed, Telegram retries read as duplicates. Surface
  failures via logs/Queues in production rather than re-dispatching
  blindly.
- Only memory/file-id/URL uploads are supported on this path;
  filesystem-path and reader uploads fail with `Unsupported` before
  any HTTP call.
