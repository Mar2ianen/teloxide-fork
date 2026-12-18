"use strict";

// Runtime component probes: fetch each /probe/components/<name> route from a
// local workerd (Miniflare) instance and assert the JSON evidence returned by
// the in-Worker Rust probes. The Bot API fixture below only intercepts the
// synthetic https://telorite-probe.invalid origin (SendMessage for the
// Throttle probe); nothing here talks to a live Telegram bot.

const assert = require("node:assert/strict");
const { readFile, readdir } = require("node:fs/promises");
const { createRequire } = require("node:module");
const { resolve, dirname, basename } = require("node:path");

const localRequire = process.env.MINIFLARE_ROOT
  ? createRequire(resolve(process.env.MINIFLARE_ROOT, "package.json"))
  : require;
const { Miniflare } = localRequire("miniflare");
const entry = resolve(process.argv[2] ?? "build/index.js");

const fixtureMessage = {
  message_id: 73, date: 1760000000, chat: { id: 42, type: "private" }, text: "pong",
};

async function outboundFixture(request) {
  const url = new URL(request.url);
  if (url.origin === "https://telorite-probe.invalid" && url.pathname.startsWith("/botfixture/")) {
    const method = url.pathname.slice("/botfixture/".length);
    assert.equal(method, "SendMessage", `unexpected Telegram method ${method}`);
    assert.equal(request.method, "POST");
    assert.deepEqual(await request.json(), { chat_id: 42, text: "throttle-pong" });
    return Response.json({ ok: true, result: fixtureMessage });
  }
  throw new Error(`unexpected outbound fetch: ${request.method} ${request.url}`);
}

async function startWorker() {
  const root = dirname(entry);
  const modules = Object.create(null);
  for (const name of (await readdir(root, { recursive: true })).sort()) {
    if (!/\.(?:js|mjs|wasm)$/.test(name)) continue;
    const data = await readFile(resolve(root, name));
    modules[name] = name.endsWith(".wasm")
      ? { type: "wasm", contents: new Uint8Array(data) }
      : { type: "esm", contents: data.toString("utf8") };
  }
  const workerName = "telorite-cloudflare-tokio-probe";
  return new Miniflare({
    telemetry: { enabled: false },
    enableDevRegistry: false,
    cf: false,
    workers: [{
      config: {
        name: workerName,
        compatibilityDate: "2026-09-02",
        compatibilityFlags: ["new_module_registry"],
        env: {
          PROBE_COMPONENTS_OAUTH: {
            type: "durable-object", worker: workerName, exportName: "ComponentsOAuth",
          },
        },
        exports: { ComponentsOAuth: { type: "durable-object", storage: "sqlite" } },
        manifest: { mainModule: basename(entry), modulesRoot: root, modules },
      },
      dev: { outboundService: { type: "fetcher", handler: outboundFixture } },
    }],
  });
}

let mf;

async function request(name) {
  const response = await mf.dispatchFetch(`http://localhost/probe/components/${name}`, {
    signal: AbortSignal.timeout(20000),
  });
  const text = await response.text();
  assert.equal(response.status, 200, `${name}: ${text}`);
  return JSON.parse(text);
}

function approx(actual, expected, label) {
  assert.equal(typeof actual, "number", `${label}: not a number`);
  assert.ok(Math.abs(actual - expected) < 1e-9, `${label}: ${actual} != ${expected}`);
}

(async () => {
  try {
    mf = await startWorker();
    const summary = {};

    const drafter = await request("drafter");
    assert.equal(drafter.component, "drafter");
    assert.deepEqual(drafter.journal, ["update:alpha", "update:beta", "finish:final"]);
    assert.deepEqual(drafter.flush_revisions, [1, 2]);
    assert.equal(drafter.output, "output:final");
    assert.ok(drafter.limiter_acquires >= 3, `limiter_acquires=${drafter.limiter_acquires}`);
    summary.drafter = { status: "PASS", journal: drafter.journal, limiter_acquires: drafter.limiter_acquires };

    const outbound = await request("outbound");
    assert.equal(outbound.component, "outbound");
    assert.equal(outbound.granted, true);
    assert.equal(outbound.in_flight_after_grant, 1);
    assert.equal(outbound.second_granted_after_window, true);
    assert.equal(outbound.actor_exited, true);
    assert.equal(outbound.in_flight_after_complete, 0);
    summary.outbound = {
      status: "PASS",
      second_wait_ms: outbound.second_wait_ms,
      actor_exited: outbound.actor_exited,
    };

    const throttle = await request("throttle");
    assert.equal(throttle.component, "throttle");
    assert.equal(throttle.sent, true);
    assert.equal(throttle.message_id, 73);
    assert.equal(throttle.chat_id, 42);
    assert.equal(throttle.actor_exited, true);
    assert.deepEqual(throttle.limits_roundtrip, {
      messages_per_sec_chat: 30,
      messages_per_min_chat: 600,
      messages_per_min_channel_or_supergroup: 600,
      messages_per_sec_overall: 30,
    });
    summary.throttle = { status: "PASS", message_id: throttle.message_id, actor_exited: throttle.actor_exited };

    const statistics = await request("statistics");
    assert.equal(statistics.component, "statistics");
    assert.deepEqual(statistics.ingest_outcomes, ["Applied", "Applied", "Applied", "Applied", "Applied"]);
    assert.equal(statistics.replay_outcome, "Duplicate");
    assert.deepEqual(statistics.author1, { messages: 2, first_day: 0, last_day: 1, active_days: 2 });
    assert.deepEqual(statistics.author3, { messages: 2, first_day: 10, last_day: 13, active_days: 2 });
    assert.equal(statistics.cumulative_returns.length, 3);
    const expectedCumulative = [[1, 3, 1], [7, 3, 2], [30, 3, 2]];
    statistics.cumulative_returns.forEach((row, index) => {
      const [horizon, eligible, returned] = expectedCumulative[index];
      assert.equal(row.horizon_days, horizon);
      assert.equal(row.eligible, eligible);
      assert.equal(row.returned, returned);
      approx(row.rate, returned / eligible, `cumulative[${index}].rate`);
    });
    assert.deepEqual(statistics.reactions_window_10_11, { "👍": 2 });
    summary.statistics = { status: "PASS", cumulative_returns: statistics.cumulative_returns };

    const moderation = await request("moderation");
    assert.equal(moderation.component, "moderation");
    assert.deepEqual(moderation.calls, [
      "prepare_batch:1", "start_prepared:11", "telegram_mute:42:expires=false", "mark_succeeded:11",
    ]);
    assert.deepEqual(moderation.outcomes, ["applied:42"]);
    assert.equal(moderation.undo_decision, "RestrictionClaimed");
    summary.moderation = { status: "PASS", calls: moderation.calls, outcomes: moderation.outcomes };

    const oauthDo = await request("oauth-do");
    assert.equal(oauthDo.component, "oauth-do");
    assert.equal(oauthDo.validated, true);
    assert.equal(oauthDo.subject, "42");
    assert.equal(oauthDo.provider, "telegram-widget");
    assert.equal(oauthDo.scope, "read");
    assert.equal(oauthDo.has_refresh_token, true);
    summary["oauth-do"] = { status: "PASS", subject: oauthDo.subject, scope: oauthDo.scope };

    const axumRmcp = await request("axum-rmcp");
    assert.equal(axumRmcp.component, "axum-rmcp");
    assert.equal(axumRmcp.axum.unknown_status, 404);
    assert.equal(axumRmcp.axum.discovery_status, 200);
    assert.equal(axumRmcp.axum.issuer, "https://components-probe.invalid");
    assert.equal(axumRmcp.axum.authorize_without_identity_status, 401);
    assert.ok(
      axumRmcp.rmcp.status === "passed" || axumRmcp.rmcp.status === "blocked",
      `rmcp status must be passed|blocked, got ${JSON.stringify(axumRmcp.rmcp)}`,
    );
    if (axumRmcp.rmcp.status === "blocked") {
      assert.equal(typeof axumRmcp.rmcp.reason, "string");
      assert.ok(axumRmcp.rmcp.reason.length > 0);
    } else {
      assert.equal(axumRmcp.rmcp.without_token_status, 401);
      assert.notEqual(axumRmcp.rmcp.with_token_status, 401);
    }
    summary["axum-rmcp"] = { status: "PASS", axum: axumRmcp.axum, rmcp: axumRmcp.rmcp };

    console.log(JSON.stringify({ components: summary }, null, 2));
  } finally {
    await mf?.dispose();
  }
})().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
