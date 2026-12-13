"use strict";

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

  const persistence = await mkdtemp(join(tmpdir(), "telorite-do-sqlite-"));
  const worker = "telorite-local-sqlite";
  const className = "SqliteProbe";
  const start = () => new Miniflare({
    telemetry: { enabled: false },
    enableDevRegistry: false,
    cf: false,
    resourcePersistencePath: persistence,
    workers: [{
      config: {
        name: worker,
        compatibilityDate: "2026-09-02",
        compatibilityFlags: ["new_module_registry"],
        env: {
          PROBE_SQLITE: { type: "durable-object", worker, exportName: className },
        },
        exports: { [className]: { type: "durable-object", storage: "sqlite" } },
        manifest: { mainModule: basename(entry), modulesRoot: root, modules },
      },
    }],
  });
  const expected = (revision) => ({
    chat_key: "-9007199254740993",
    payload_hex: "0080FF2A",
    revision,
  });
  let mf;
  try {
    mf = start();
    const request = async (method) => {
      const response = await mf.dispatchFetch("http://localhost/probe/sqlite", {
        method, signal: AbortSignal.timeout(10000),
      });
      const text = await response.text();
      assert.equal(response.status, 200, text);
      return JSON.parse(text);
    };
    assert.equal(await request("GET"), null);
    assert.deepEqual(await request("POST"), expected(1));
    const concurrent = await Promise.all([request("POST"), request("POST")]);
    assert.deepEqual(concurrent.toSorted((a, b) => a.revision - b.revision), [expected(2), expected(3)]);
    assert.deepEqual(await request("GET"), expected(3));

    await mf.dispose();
    mf = start();
    assert.deepEqual(await request("GET"), expected(3));
    assert.deepEqual(await request("POST"), expected(4));
    console.log(JSON.stringify({ sqlite: "Durable Object", persisted_after_restart: true, ...expected(4) }));
  } finally {
    await mf?.dispose();
    await rm(persistence, { recursive: true, force: true });
  }
})().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
