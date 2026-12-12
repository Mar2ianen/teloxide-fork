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
async function outboundFixture(request) {
  const url = new URL(request.url);
  if (url.origin === "https://telorite-probe.invalid") {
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
        ...(loopbackPort ? { env: {
          PROBE_LOOPBACK_PORT: { type: "text", value: String(loopbackPort) },
        } } : {}),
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
      const [transport] = await request("/probe/fetch-fixture");
      assert.deepEqual(transport, ["json", "document", "photo"]);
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
