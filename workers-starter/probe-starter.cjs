"use strict";

// Local probe for the starter: real workerd (Miniflare) + SQLite DO
// receipt, fake Bot API HTTP server recording sent methods.
// Asserts: first webhook dispatches once (sendMessage recorded),
// identical redelivery is acknowledged as duplicate without a second
// send, wrong webhook secret is rejected (401) and a missing secret
// rejects everything (503, fail-closed), batch bodies are rejected
// (400), unknown paths are 404, and the receipt survives a workerd
// restart on the same persistence directory.

const assert = require("node:assert/strict");
const { mkdtemp, readFile, readdir, rm } = require("node:fs/promises");
const { createRequire } = require("node:module");
const { tmpdir } = require("node:os");
const { basename, dirname, join, resolve } = require("node:path");

const localRequire = process.env.MINIFLARE_ROOT
  ? createRequire(resolve(process.env.MINIFLARE_ROOT, "package.json"))
  : require;
const { Miniflare } = localRequire("miniflare");

(async () => {
  const entry = resolve(process.argv[2] ?? "build/index.js");
  const root = dirname(entry);
  const modules = Object.create(null);
  for (const name of (await readdir(root, { recursive: true })).sort()) {
    if (!/\.(?:js|mjs|wasm)$/.test(name)) continue;
    const bytes = await readFile(resolve(root, name));
    modules[name] = name.endsWith(".wasm")
      ? { type: "wasm", contents: new Uint8Array(bytes) }
      : { type: "esm", contents: bytes.toString("utf8") };
  }

  const sent = [];
  // The outbound fixture below fabricates Bot API responses for this
  // loopback origin; no real HTTP server is contacted.
  const apiPort = 8787;
  const fixtureMe = {
    id: 424242, is_bot: true, first_name: "Starter", username: "starter_bot",
    can_join_groups: true, can_read_all_group_messages: false,
    supports_inline_queries: false, needs_inline_query_location: false,
    can_connect_to_business: false, supports_guest_queries: false,
    supports_join_request_queries: false, has_topics_enabled: false,
    allows_users_to_create_topics: false, has_topic_sidebar: false,
    can_manage_bots: false, has_main_web_app: false,
  };
  const fixtureMessage = {
    message_id: 9001, date: 1700000000,
    chat: { id: 42, type: "private", first_name: "T" },
  };

  const persistence = await mkdtemp(join(process.env.TMPDIR || tmpdir(), "telorite-starter-"));

  const start = (dir = persistence, withSecret = true) =>
    new Miniflare({
      telemetry: { enabled: false },
      enableDevRegistry: false,
      cf: false,
      resourcePersistencePath: dir,
      workers: [
        {
          config: {
            name: "teloxide-workers-starter",
            compatibilityDate: "2026-09-02",
            compatibilityFlags: ["new_module_registry"],
            env: {
              RECEIPTS: {
                type: "durable-object",
                worker: "teloxide-workers-starter",
                exportName: "ReceiptStore",
              },
              TELEGRAM_BOT_TOKEN: { type: "text", value: "123456:probe-token" },
              ...(withSecret
                ? { WEBHOOK_SECRET: { type: "text", value: "probe-secret" } }
                : {}),
              TELEGRAM_API_URL: { type: "text", value: `http://127.0.0.1:${apiPort}` },
            },
            exports: {
              ReceiptStore: { type: "durable-object", storage: "sqlite" },
            },
            manifest: { mainModule: basename(entry), modulesRoot: root, modules },
          },
          dev: {
            outboundService: {
              type: "fetcher",
              handler: async (request) => {
                const url = new URL(request.url);
                if (url.hostname === "127.0.0.1" && Number(url.port) === apiPort) {
                  const method = url.pathname.split("/").pop();
                  let bodyText = "";
                  try {
                    bodyText = await request.text();
                  } catch {}
                  sent.push({ url: url.pathname, body: bodyText });
                  const lowered = method.toLowerCase();
                  const payload = lowered === "getme" ? fixtureMe
                    : ["sendmessage", "editmessagetext", "senddocument", "sendphoto"].includes(lowered) ? fixtureMessage
                    : true;
                  return Response.json({ ok: true, result: payload });
                }
                return Response.json({ ok: false, description: "unexpected outbound" }, { status: 502 });
              },
            },
          },
        },
      ],
    });

  const update = {
    update_id: 777001,
    message: {
      message_id: 5,
      date: 1700000000,
      chat: { id: 42, type: "private", first_name: "T" },
      from: { id: 7, is_bot: false, first_name: "T" },
      text: "/ping",
    },
  };

  let mf;
  try {
    mf = start();
    const post = async (headers = {}) => {
      const response = await mf.dispatchFetch("http://localhost/webhook", {
        method: "POST",
        headers: { "content-type": "application/json", ...headers },
        body: JSON.stringify(update),
        signal: AbortSignal.timeout(20000),
      });
      const text = await response.text();
      let body;
      try {
        body = JSON.parse(text);
      } catch {
        body = { raw: text };
      }
      return { status: response.status, body };
    };

    const wrongSecret = await post({ "x-telegram-bot-api-secret-token": "wrong" });
    assert.equal(wrongSecret.status, 401, JSON.stringify(wrongSecret));

    // Starter contract: single-update deliveries only; batch bodies are
    // rejected at the webhook layer without dispatching anything.
    const batch = await mf.dispatchFetch("http://localhost/webhook", {
      method: "POST",
      headers: {
        "content-type": "application/json",
        "x-telegram-bot-api-secret-token": "probe-secret",
      },
      body: JSON.stringify([update, update]),
      signal: AbortSignal.timeout(20000),
    });
    assert.equal(batch.status, 400, `batch status ${batch.status}`);
    await batch.text();

    // Only POST /webhook exists in the starter: unknown paths and the
    // experiment's old probe routes are gone.
    for (const path of ["/nope", "/probe/runtime"]) {
      const unknown = await mf.dispatchFetch(`http://localhost${path}`, {
        signal: AbortSignal.timeout(20000),
      });
      assert.equal(unknown.status, 404, `${path} status ${unknown.status}`);
      await unknown.text();
    }

    const first = await post({ "x-telegram-bot-api-secret-token": "probe-secret" });
    assert.equal(first.status, 200, JSON.stringify(first));
    assert.equal(first.body.duplicate, false);
    const sendsAfterFirst = sent.filter((s) => s.url.toLowerCase().includes("sendmessage"));
    assert.equal(sendsAfterFirst.length, 1, JSON.stringify(sent));

    const second = await post({ "x-telegram-bot-api-secret-token": "probe-secret" });
    assert.equal(second.status, 200, JSON.stringify(second));
    assert.equal(second.body.duplicate, true);
    assert.equal(
      sent.filter((s) => s.url.toLowerCase().includes("sendmessage")).length,
      1,
      "duplicate delivery must not re-dispatch",
    );

    await mf.dispose();
    mf = start();
    const afterRestart = await post({ "x-telegram-bot-api-secret-token": "probe-secret" });
    assert.equal(afterRestart.body.duplicate, true, "receipt must survive restart");
    assert.equal(sent.filter((s) => s.url.toLowerCase().includes("sendmessage")).length, 1);

    // Fail-closed: with WEBHOOK_SECRET unset, every delivery is rejected
    // (503) before body read/receipt — even with the formerly correct header.
    await mf.dispose();
    mf = undefined;
    const noSecretPersistence = await mkdtemp(
      join(process.env.TMPDIR || tmpdir(), "telorite-starter-nosecret-"),
    );
    const mfNoSecret = start(noSecretPersistence, false);
    try {
      const rejected = await mfNoSecret.dispatchFetch("http://localhost/webhook", {
        method: "POST",
        headers: {
          "content-type": "application/json",
          "x-telegram-bot-api-secret-token": "probe-secret",
        },
        body: JSON.stringify(update),
        signal: AbortSignal.timeout(20000),
      });
      assert.equal(rejected.status, 503, `missing-secret status ${rejected.status}`);
      await rejected.text();
    } finally {
      await mfNoSecret.dispose();
      await rm(noSecretPersistence, { recursive: true, force: true });
    }
    assert.equal(
      sent.filter((s) => s.url.toLowerCase().includes("sendmessage")).length,
      1,
      "missing-secret delivery must not dispatch",
    );

    console.log(JSON.stringify({
      starter: "webhook->receipt->dispatcher->bot",
      sendMessage_count: 1,
      duplicate_after_restart: true,
      wrong_secret_status: wrongSecret.status,
      batch_status: batch.status,
      unknown_path_status: 404,
      missing_secret_status: 503,
    }));
  } finally {
    await mf?.dispose();
    await rm(persistence, { recursive: true, force: true });
  }
})().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
