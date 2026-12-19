"use strict";

const assert = require("node:assert/strict");
const { readFile, readdir } = require("node:fs/promises");
const { createRequire } = require("node:module");
const { createServer } = require("node:http");
const { once } = require("node:events");
const { resolve, dirname } = require("node:path");
const { gzipSync } = require("node:zlib");

const localRequire = process.env.MINIFLARE_ROOT
  ? createRequire(resolve(process.env.MINIFLARE_ROOT, "package.json"))
  : require;
const { Miniflare } = localRequire("miniflare");
const entry = resolve(process.argv[2] ?? "build/index.js");
const live = process.argv.includes("--live-network");

let waiting = [];
let arrivals = 0;
const transportReceipts = [];
const botMethods = [];
const from = { id: 8, is_bot: false, first_name: "Fixture user" };
const fixtureMe = {
  id: 7, is_bot: true, first_name: "Fixture bot", username: "fixture_bot",
  can_join_groups: true, can_read_all_group_messages: false, supports_inline_queries: false,
  needs_inline_query_location: false, can_connect_to_business: false,
  supports_guest_queries: false, supports_join_request_queries: false, has_topics_enabled: false,
  allows_users_to_create_topics: false, has_topic_sidebar: false, can_manage_bots: false,
  has_main_web_app: false,
};
const fixtureMessage = { message_id: 73, date: 1760000000, chat: { id: 42, type: "private" }, text: "pong" };

async function botApiFixture(request, method, recordMethod = true) {
  assert.equal(request.method, "POST");
  if (recordMethod) botMethods.push(method);
  let result;
  if (method === "SendDocument" || method === "SendPhoto") {
    const field = method === "SendDocument" ? "document" : "photo";
    const form = await request.formData();
    assert.equal(form.get("chat_id"), "42");
    const reference = form.get(field);
    assert.match(reference, /^attach:\/\//);
    const key = reference.slice("attach://".length);
    assert.deepEqual([...form.keys()].sort(), ["chat_id", field, key].sort());
    const attachment = form.get(key);
    assert.equal(attachment.name, field === "document" ? "fixture.bin" : "fixture.jpg");
    assert.deepEqual(Buffer.from(await attachment.arrayBuffer()), Buffer.from([0, 128, 255, ...Buffer.from("payload")]));
    result = fixtureMessage;
  } else if (method === "SendMediaGroup") {
    const form = await request.formData();
    assert.equal(form.get("chat_id"), "42");
    const media = JSON.parse(form.get("media"));
    assert.equal(media.length, 3);
    const expected = [
      ["fixture-first.jpg", "shared-photo-data"],
      ["fixture-second.jpg", "shared-photo-data"],
      ["fixture-other.jpg", "other-photo-data"],
    ];
    const keys = [];
    for (const [index, item] of media.entries()) {
      assert.equal(item.type, "photo");
      assert.match(item.media, /^attach:\/\//);
      const key = item.media.slice("attach://".length);
      keys.push(key);
      const parts = form.getAll(key);
      assert.equal(parts.length, 1, `one file part expected for occurrence ${index}`);
      const [filename, bytes] = expected[index];
      assert.equal(parts[0].name, filename);
      assert.deepEqual(Buffer.from(await parts[0].arrayBuffer()), Buffer.from(bytes));
    }
    assert.equal(new Set(keys).size, expected.length);
    assert.deepEqual([...form.keys()].sort(), ["chat_id", "media", ...keys].sort());
    result = [74, 75, 76].map((message_id) => ({ ...fixtureMessage, message_id }));
  } else if (method === "EditMessageText") {
    const form = await request.formData();
    assert.deepEqual(Object.fromEntries(form), {
      chat_id: "42", message_id: "73", text: "<b>x</b>&lt;&amp;", parse_mode: "HTML",
    });
    result = fixtureMessage;
  } else {
    const expected = {
      GetMe: [{}, fixtureMe],
      SendMessage: [{ chat_id: 42, text: "pong" }, fixtureMessage],
      AnswerCallbackQuery: [{ callback_query_id: "fixture-callback" }, true],
    }[method];
    assert(expected, `Unexpected Telegram method ${method}`);
    assert.deepEqual(await request.json(), expected[0]);
    result = expected[1];
  }
  return Response.json({ ok: true, result });
}

async function outboundFixture(request) {
  const url = new URL(request.url);
  if (url.origin === "https://telorite-probe.invalid" && url.pathname.startsWith("/botfixture/")) {
    const method = url.pathname.slice("/botfixture/".length);
    try {
      return await botApiFixture(request, method);
    } catch (error) {
      console.error("Bot API fixture assertion:", method, error);
      throw error;
    }
  }
  if (url.origin === "https://telorite-probe.invalid") {
    switch (url.pathname) {
      case "/gateway//telegram/botfixture/GetMe":
        transportReceipts.push("prefix-json");
        return botApiFixture(request, "GetMe", false);
      case "/gateway//telegram/botfixture/SendPhoto":
        transportReceipts.push("prefix-multipart");
        return botApiFixture(request, "SendPhoto", false);
      case "/gateway//telegram/botfixture/SendMediaGroup":
        transportReceipts.push("prefix-multipart-occurrences");
        return botApiFixture(request, "SendMediaGroup", false);
      case "/gateway//telegram/file/botfixture/writer/my%20photo.jpg":
        assert.equal(request.method, "GET");
        transportReceipts.push("prefix-writer");
        return new Response("prefixed writer");
      case "/gateway//telegram/file/botfixture/stream/my%20photo.jpg":
        assert.equal(request.method, "GET");
        transportReceipts.push("prefix-stream");
        return new Response("prefixed stream");
    }
    if (url.pathname === "/file/botfixture/document.txt") {
      assert.equal(request.method, "GET");
      transportReceipts.push("download");
      return new Response("ordinary file bytes");
    }
    if (url.pathname === "/controlled-timeout") {
      assert.equal(request.method, "GET");
      return new Promise((reply) => setTimeout(() => reply(new Response("too late")), 300));
    }
    assert.equal(request.method, "POST");
    const name = url.pathname.slice(1);
    if (name === "json") {
      assert.match(request.headers.get("content-type"), /^application\/json\b/);
      assert.deepEqual(await request.json(), { chat_id: 42, text: "é & <b>text</b>" });
    } else {
      assert(["document", "photo"].includes(name));
      assert.match(request.headers.get("content-type"), /^multipart\/form-data;.*boundary=/);
      const form = await request.formData();
      assert.deepEqual([...form.keys()].sort(), ["caption", "chat_id", name].sort());
      assert.equal(form.get("chat_id"), "42");
      assert.equal(form.get("caption"), "é");
      const file = form.get(name);
      assert.equal(file.name, name === "document" ? "fixture.bin" : "fixture.jpg");
      assert.equal(file.type, "application/octet-stream");
      assert.deepEqual(Buffer.from(await file.arrayBuffer()), Buffer.from([0, 128, 255, ...Buffer.from("payload")]));
    }
    transportReceipts.push(name);
    return Response.json({ received: name });
  }
  assert.equal(request.method, "GET");
  assert.equal(request.url, "https://example.com/");
  arrivals += 1;
  return new Promise((resolveResponse, reject) => {
    const timer = setTimeout(() => reject(new Error("second Fetch did not overlap")), 2500);
    waiting.push(() => {
      clearTimeout(timer);
      resolveResponse(new Response("outbound fixture"));
    });
    if (waiting.length === 2) {
      const pair = waiting;
      waiting = [];
      pair.forEach((reply) => reply());
    }
  });
}

let mf;

async function startWorker(loopbackPort) {
  const root = dirname(entry);
  const modules = Object.create(null);
  for (const name of (await readdir(root, { recursive: true })).sort()) {
    if (!/\.(?:js|mjs|wasm)$/.test(name)) continue;
    const data = await readFile(resolve(root, name));
    modules[name] = name.endsWith(".wasm")
      ? { type: "wasm", contents: new Uint8Array(data) }
      : { type: "esm", contents: data.toString("utf8") };
  }
  return new Miniflare({
    telemetry: { enabled: false },
    enableDevRegistry: false,
    cf: false,
    workers: [{
      config: {
        name: "telorite-cloudflare-tokio-probe",
        compatibilityDate: "2026-09-02",
        compatibilityFlags: ["new_module_registry"],
        env: {
          PROBE_SQLITE: {
            type: "durable-object", worker: "telorite-cloudflare-tokio-probe", exportName: "SqliteProbe",
          },
          ...(loopbackPort ? {
            PROBE_LOOPBACK_PORT: { type: "text", value: String(loopbackPort) },
          } : {}),
        },
        exports: { SqliteProbe: { type: "durable-object", storage: "sqlite" } },
        manifest: { mainModule: require("node:path").basename(entry), modulesRoot: root, modules },
      },
      ...(live ? {} : { dev: { outboundService: { type: "fetcher", handler: outboundFixture } } }),
    }],
  });
}

async function request(path) {
  const started = performance.now();
  const response = await mf.dispatchFetch("http://localhost" + path, { signal: AbortSignal.timeout(15000) });
  const text = await response.text();
  assert.equal(response.status, 200, `${path}: ${text}`);
  return [JSON.parse(text), performance.now() - started];
}

function percentile(samples, p) {
  return samples.toSorted((a, b) => a - b)[Math.ceil(samples.length * p) - 1];
}

async function procMemory() {
  if (process.platform !== "linux") return null;
  let pid;
  let candidates;
  try {
    pid = (await readFile("/proc/self/status", "utf8")).match(/^Pid:\s+(\d+)/m)?.[1];
    if (!pid) return null;
    candidates = (await readdir("/proc")).filter((name) => /^\d+$/.test(name));
  } catch (error) {
    if (error.code === "ENOENT" || error.code === "EACCES") return null;
    throw error;
  }
  for (const candidate of candidates) {
    try {
      const status = await readFile(`/proc/${candidate}/status`, "utf8");
      if (status.match(/^PPid:\s+(\d+)/m)?.[1] !== pid || !/^Name:\s+workerd\s*$/m.test(status)) continue;
      const rss = status.match(/^VmRSS:\s+(\d+)/m)?.[1];
      const peak = status.match(/^VmHWM:\s+(\d+)/m)?.[1];
      if (rss && peak) return { rss_kib: Number(rss), peak_rss_kib: Number(peak) };
    } catch (error) {
      if (error.code !== "ENOENT" && error.code !== "EACCES" && error.code !== "EPERM") throw error;
    }
  }
  return null;
}

(async () => {
  let tcpFixture;
  let tcpArrivals = [];
  let releaseTcpResponses = [];
  let started;
  try {
    if (!live) {
      tcpFixture = createServer((request, response) => {
        tcpArrivals.push([request.method, request.url]);
        releaseTcpResponses.push(() => {
          response.writeHead(200, { "x-probe": "loopback", connection: "close" });
          response.end();
        });
        if (releaseTcpResponses.length === 3) {
          releaseTcpResponses.splice(0).forEach((reply) => reply());
        }
      });
      tcpFixture.listen(0, "127.0.0.1");
      await once(tcpFixture, "listening");
    }
    started = performance.now();
    mf = await startWorker(tcpFixture?.address().port);
    const [runtime] = await request("/probe/runtime");
    const coldToFirstResponseMs = performance.now() - started;
    assert.deepEqual(runtime.runtime, {
      spawned: 16, local: 23, received: [7, 9], cancelled: true, timed_out: true,
    });
    const [leaseEvidence] = await request("/probe/leases");
    assert.deepEqual(leaseEvidence, {
      std_monotonic_clock: true, inmem_backend: true, inmem_transaction: true,
      acquire_renew_expiry_fencing_release: true,
    });
    const samples = [];
    for (let i = 0; i < 50; i++) {
      const [dispatch, ms] = await request("/probe/dispatch");
      assert.deepEqual(dispatch, { handled: 42, filtered: true });
      samples.push(ms);
    }
    let network;
    if (live) {
      // Report both attempts even when DNS or one transport is unavailable.
      const checks = await Promise.allSettled([
        request("/probe/https").then(([https]) => assert.deepEqual(https.statuses, [200, 200])),
        request("/probe/tcp").then(([tcp]) => assert(tcp.http_reply_bytes > 0)),
      ]);
      network = Object.fromEntries(["https_fetch", "tokio_tcp"].map((kind, index) => {
        const check = checks[index];
        return [kind, check.status === "fulfilled" ? "passed" : String(check.reason)];
      }));
      if (checks.some((check) => check.status === "rejected")) process.exitCode = 1;
    } else {
      const [https] = await request("/probe/https");
      assert.deepEqual(https.statuses, [200, 200]);
      assert.equal(arrivals, 2, "both Fetch requests hit the controlled outbound service");
      const command = {
        update_id: 1, message: {
          ...fixtureMessage, text: "/ping@fixture_bot", from,
          reply_to_message: {
            ...fixtureMessage, message_id: 72, text: "previous",
            reply_to_message: { ...fixtureMessage, message_id: 71, text: "first" },
          },
        },
      };
      const chatCallback = JSON.parse(await readFile(resolve(
        __dirname, "../../crates/teloxide-core/tests/fixtures/callback-reply-inaccessible-pin.json",
      ), "utf8"));
      const inlineCallback = { update_id: 5, callback_query: {
        id: "fixture-callback", from, inline_message_id: "fixture-inline", chat_instance: "fixture-chat", data: "fixture",
      } };
      const dispatchFixture = (body, extraHeaders = {}) => mf.dispatchFetch("http://localhost/probe/teloxide-fixture", {
        method: "POST",
        headers: {
          "content-type": "application/json",
          "content-length": String(Buffer.byteLength(body)),
          ...extraHeaders,
        },
        body,
        signal: AbortSignal.timeout(15000),
      });
      const bot = await dispatchFixture(JSON.stringify([command, chatCallback]), {
        "x-fixture-reply-chain": "1",
      });
      const result = await bot.text();
      assert.equal(bot.status, 200, result);
      assert.deepEqual(JSON.parse(result), {
        bot_id: 7, dispatched: 2, sqlite_revision: 1, events: [["command", 1], ["callback", 2]],
      });
      assert.deepEqual(botMethods, ["GetMe", "SendMessage", "EditMessageText", "SendDocument", "SendPhoto", "AnswerCallbackQuery"]);
      const one = await dispatchFixture(JSON.stringify(inlineCallback));
      const oneBody = await one.text();
      assert.equal(one.status, 200, oneBody);
      assert.deepEqual(JSON.parse(oneBody), {
        bot_id: 7, dispatched: 1, sqlite_revision: 2, events: [["callback", 5]],
      });
      const mixed = JSON.parse(await readFile(resolve(__dirname, "../../crates/teloxide-core/tests/fixtures/message-reply-pinned.json"), "utf8"));
      const policy = await dispatchFixture(JSON.stringify([
        mixed,
        { update_id: 4, message: { ...fixtureMessage, text: "/fail@fixture_bot", from } },
      ]), { "x-fixture-reply-chain": "2" });
      const policyBody = await policy.text();
      assert.equal(policy.status, 200, policyBody);
      assert.deepEqual(JSON.parse(policyBody), {
        bot_id: 7, dispatched: 2, sqlite_revision: 3, events: [["default", 3], ["error", 4]],
      });
      const cancel = await dispatchFixture(JSON.stringify([command, inlineCallback]), {
        "x-fixture-dispatch-cancel": "1",
      });
      const cancelBody = await cancel.text();
      assert.equal(cancel.status, 200, cancelBody);
      const cancellation = JSON.parse(cancelBody);
      assert.deepEqual(cancellation.started.sort((a, b) => a - b), [1, 5]);
      assert.equal(cancellation.cancelled, 2);
      const blocked = await dispatchFixture(JSON.stringify([
        command, inlineCallback, { ...command, update_id: 6 }, { ...command, update_id: 7 },
      ]), { "x-fixture-dispatch-cancel": "2" });
      const blockedBody = await blocked.text();
      assert.equal(blocked.status, 200, blockedBody);
      assert.deepEqual(JSON.parse(blockedBody), { started: [1, 5], cancelled: 2 });
      assert.deepEqual(botMethods.slice(6), ["GetMe", "AnswerCallbackQuery", "GetMe", "GetMe", "GetMe"]);
      assert.equal((await dispatchFixture("x".repeat(8193))).status, 413);
      assert.equal(botMethods.length, 11);
      const [transport] = await request("/probe/fetch-fixture");
      assert.deepEqual(transport, [
        "json", "document", "photo", "download",
        "prefix-json", "prefix-multipart",
        "prefix-multipart-occurrences", "prefix-multipart-occurrences",
        "prefix-writer", "prefix-stream",
      ]);
      assert.deepEqual(transportReceipts, transport);

      const tcp = await Promise.all(Array.from({ length: 3 }, () => request("/probe/tcp")));
      assert(tcp.every(([reply]) => reply.http_reply_bytes > 0));
      assert.deepEqual(tcpArrivals, [["HEAD", "/"], ["HEAD", "/"], ["HEAD", "/"]]);
      network = "fixture: concurrent Fetch and Reqwest JSON/multipart; real concurrent TCP to loopback; no external TLS/Telegram";
    }
    const sizes = [];
    for (const file of (await readdir(dirname(entry))).filter((name) => name.endsWith(".wasm"))) {
      const bytes = await readFile(resolve(dirname(entry), file));
      sizes.push({ file, raw: bytes.length, gzip: gzipSync(bytes, { level: 9 }).length });
    }
    assert(sizes.length > 0);
    console.log(JSON.stringify({
      launch_to_first_response_ms: coldToFirstResponseMs,
      dispatch_fixture_round_trip_ms: { samples: samples.length, p50: percentile(samples, 0.50), p95: percentile(samples, 0.95) },
      in_memory_leases: leaseEvidence,
      workerd_process_memory: await procMemory(),
      worker_wasm_sizes: sizes,
      network,
    }, null, 2));
  } finally {
    await mf?.dispose();
    tcpFixture?.closeAllConnections();
    tcpFixture?.close();
  }
})().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
