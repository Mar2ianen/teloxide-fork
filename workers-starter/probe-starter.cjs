"use strict";

// Local probe for the starter: real workerd (Miniflare) + SQLite DO
// receipt, fake Bot API HTTP server recording sent methods.
// Asserts: first webhook dispatches once (sendMessage recorded),
// identical redelivery is acknowledged as duplicate without a second
// send, two concurrent identical deliveries dispatch exactly once
// ({duplicate:false} + {duplicate:true}), wrong webhook secret is
// rejected (401) and a missing secret rejects everything (503,
// fail-closed), batch bodies are rejected (400), unknown paths are
// 404, the receipt survives a workerd restart on the same persistence
// directory, and a dispatch failure after the receipt is claimed is
// the documented at-most-once loss: first delivery 502s with exactly
// one (failed) sendMessage attempt, redelivery after the fix reads
// as duplicate:true with no further sendMessage.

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

  // `failSendApi` injects a Bot API failure for sendMessage only
  // (HTTP 500 + Telegram error envelope): getMe still succeeds, so
  // dispatch resolves Me, the handler's send fails, and the webhook
  // takes the transport_error -> 502 path after claiming the receipt.
  const start = (dir = persistence, withSecret = true, { failSendApi = false } = {}) =>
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
                  if (failSendApi && lowered === "sendmessage") {
                    return Response.json(
                      { ok: false, description: "Internal Server Error: probe injected sendMessage failure", error_code: 500 },
                      { status: 500 },
                    );
                  }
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

  const makeUpdate = (updateId) => ({
    update_id: updateId,
    message: {
      message_id: 5,
      date: 1700000000,
      chat: { id: 42, type: "private", first_name: "T" },
      from: { id: 7, is_bot: false, first_name: "T" },
      text: "/ping",
    },
  });
  const update = makeUpdate(777001);
  const concurrentUpdate = makeUpdate(777003);
  const failureUpdate = makeUpdate(777002);
  const sendAttempts = () =>
    sent.filter((s) => s.url.toLowerCase().includes("sendmessage")).length;

  let mf;
  try {
    mf = start();
    const post = async (headers = {}, upd = update) => {
      const response = await mf.dispatchFetch("http://localhost/webhook", {
        method: "POST",
        headers: { "content-type": "application/json", ...headers },
        body: JSON.stringify(upd),
        // Generous: an injected HTTP 500 sendMessage failure carries
        // teloxide-core's 10s server-error delay inside its 17s budget.
        signal: AbortSignal.timeout(30000),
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

    // Concurrent identical deliveries: the DO serializes the claim,
    // exactly one dispatch happens, and the responses are one
    // {duplicate:false} and one {duplicate:true} in some order.
    const sendsBeforeConcurrent = sendAttempts();
    const [concurrentA, concurrentB] = await Promise.all([
      post({ "x-telegram-bot-api-secret-token": "probe-secret" }, concurrentUpdate),
      post({ "x-telegram-bot-api-secret-token": "probe-secret" }, concurrentUpdate),
    ]);
    assert.equal(concurrentA.status, 200, JSON.stringify(concurrentA));
    assert.equal(concurrentB.status, 200, JSON.stringify(concurrentB));
    assert.deepEqual(
      [concurrentA.body.duplicate, concurrentB.body.duplicate].sort(),
      [false, true],
      `concurrent duplicates ${JSON.stringify([concurrentA.body, concurrentB.body])}`,
    );
    assert.equal(
      sendAttempts() - sendsBeforeConcurrent,
      1,
      "concurrent identical deliveries must dispatch exactly once",
    );

    const first = await post({ "x-telegram-bot-api-secret-token": "probe-secret" });
    assert.equal(first.status, 200, JSON.stringify(first));
    assert.equal(first.body.duplicate, false);
    const sendsAfterFirst = sent.filter((s) => s.url.toLowerCase().includes("sendmessage"));
    // 1 from the concurrent winner above + this first sequential dispatch.
    assert.equal(sendsAfterFirst.length, 2, JSON.stringify(sent));

    const second = await post({ "x-telegram-bot-api-secret-token": "probe-secret" });
    assert.equal(second.status, 200, JSON.stringify(second));
    assert.equal(second.body.duplicate, true);
    assert.equal(
      sent.filter((s) => s.url.toLowerCase().includes("sendmessage")).length,
      2,
      "duplicate delivery must not re-dispatch",
    );

    await mf.dispose();
    mf = start();
    const afterRestart = await post({ "x-telegram-bot-api-secret-token": "probe-secret" });
    assert.equal(afterRestart.body.duplicate, true, "receipt must survive restart");
    assert.equal(sent.filter((s) => s.url.toLowerCase().includes("sendmessage")).length, 2);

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
      2,
      "missing-secret delivery must not dispatch",
    );

    // Failure-after-claim (documented at-most-once loss): the receipt
    // is claimed before dispatch, so when the handler's sendMessage
    // fails the webhook returns 502 with exactly one (failed) attempt,
    // and a redelivery after the Bot API is fixed reads as
    // duplicate:true with NO further sendMessage.
    const failurePersistence = await mkdtemp(
      join(process.env.TMPDIR || tmpdir(), "telorite-starter-failure-"),
    );
    try {
      const sendsBeforeFailure = sendAttempts();
      mf = start(failurePersistence, true, { failSendApi: true });
      const failed = await post(
        { "x-telegram-bot-api-secret-token": "probe-secret" },
        failureUpdate,
      );
      assert.equal(failed.status, 502, JSON.stringify(failed));
      assert.equal(
        sendAttempts() - sendsBeforeFailure,
        1,
        "failing delivery must attempt sendMessage exactly once",
      );

      await mf.dispose();
      mf = start(failurePersistence);
      const redelivered = await post(
        { "x-telegram-bot-api-secret-token": "probe-secret" },
        failureUpdate,
      );
      assert.equal(redelivered.status, 200, JSON.stringify(redelivered));
      assert.equal(redelivered.body.duplicate, true, "claimed receipt must deduplicate the redelivery");
      assert.equal(
        sendAttempts() - sendsBeforeFailure,
        1,
        "redelivery after failure-after-claim must not re-dispatch (documented loss)",
      );
      await mf.dispose();
      mf = undefined;
    } finally {
      await mf?.dispose();
      mf = undefined;
      await rm(failurePersistence, { recursive: true, force: true });
    }

    console.log(JSON.stringify({
      starter: "webhook->receipt->dispatcher->bot",
      // 1 concurrent winner + 1 sequential first + 1 failed attempt.
      sendMessage_count: sendAttempts(),
      duplicate_after_restart: true,
      concurrent_duplicate_suppressed: true,
      failure_after_claim_duplicate: true,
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
