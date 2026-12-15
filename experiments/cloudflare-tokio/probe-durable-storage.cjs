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

  const persistence = await mkdtemp(join(tmpdir(), "telorite-do-v2-"));
  const worker = "telorite-local-v2-storage";
  const className = "DurableStorageContract";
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
          PROBE_STORAGE: { type: "durable-object", worker, exportName: className },
        },
        exports: { [className]: { type: "durable-object", storage: "sqlite" } },
        manifest: { mainModule: basename(entry), modulesRoot: root, modules },
      },
    }],
  });
  let mf;
  try {
    mf = start();
    const request = async (path, method = "POST") => {
      const response = await mf.dispatchFetch("http://localhost/probe/durable-storage/" + path, {
        method, signal: AbortSignal.timeout(10000),
      });
      const text = await response.text();
      assert.equal(response.status, 200, text);
      return JSON.parse(text);
    };
    const contract = await request("contract");
    assert.equal(contract.leases, true);
    assert.equal(contract.transactions, true);
    assert.equal(contract.tx_rollback_discarded, true);
    assert.equal(contract.tx_commit_applied, true);
    assert.equal(contract.tx_cas_mismatch_stays_usable, true);
    assert.equal(contract.tx_nested_begin_conflict, true);
    assert.equal(contract.tx_lease, true);
    assert.equal(contract.tx_lease_conflict_rejected, true);
    assert.equal(contract.intervening_lease_intact, true);
    const fencing = [
      contract.lease_fencing_first,
      contract.lease_fencing_second,
      contract.lease_fencing_third,
      contract.lease_fencing_fourth,
    ];
    assert.ok(fencing.every((value) => Number.isSafeInteger(value) && value > 0), fencing);
    assert.ok(
      fencing.every((value, index) => index === 0 || value > fencing[index - 1]),
      `fencing must strictly increase: ${fencing}`,
    );
    assert.equal(await request("prepare"), true);
    const race = await Promise.all([request("first"), request("second")]);
    assert.deepEqual(race.toSorted(), [false, true]);
    const winner = [race[0] ? 1 : 2];
    assert.deepEqual(await request("race", "GET"), winner);

    await mf.dispose();
    mf = start();
    assert.deepEqual(await request("persisted", "GET"), [0, 128, 255, 42]);
    assert.deepEqual(await request("race", "GET"), winner);
    const afterRestart = await request("lease-after-restart", "GET");
    assert.ok(
      Number.isSafeInteger(afterRestart.fencing)
        && afterRestart.fencing > contract.lease_fencing_fourth,
      `fencing must survive restart: ${JSON.stringify(afterRestart)} vs ${contract.lease_fencing_fourth}`,
    );
    console.log(JSON.stringify({
      storage_v2: "Durable Object",
      cas_winners: 1,
      persisted_after_restart: true,
      leases: true,
      transactions: true,
      tx_lease_conflict_rejected: contract.tx_lease_conflict_rejected,
      intervening_lease_intact: contract.intervening_lease_intact,
      lease_fencing: [...fencing, afterRestart.fencing],
    }));
  } finally {
    await mf?.dispose();
    await rm(persistence, { recursive: true, force: true });
  }
})().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
