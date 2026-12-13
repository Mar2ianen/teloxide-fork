"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const bytes = fs.readFileSync(process.argv[2]);
const moduleObject = new WebAssembly.Module(bytes);
// wasm-bindgen metadata can retain host imports. This deliberately does not
// exercise random-token/JS behavior: an accidental host call fails the probe.
const imports = Object.create(null);
for (const { module, name, kind } of WebAssembly.Module.imports(moduleObject)) {
  assert.equal(kind, "function", `unexpected host import type: ${module}.${name}`);
  (imports[module] ??= Object.create(null))[name] = () => {
    throw new Error(`portable storage/auth unexpectedly called ${module}.${name}`);
  };
}
const instance = new WebAssembly.Instance(moduleObject, imports);
assert.equal(instance.exports.storage_v2_probe(), 1);
assert.equal(instance.exports.storage_lease_probe(), 1);
const auth = process.argv[3] === "--auth";
if (auth) {
  assert.equal(instance.exports.auth_scopes_probe(), 1);
  assert.equal(instance.exports.auth_storage_probe(), 1);
} else {
  assert.equal(instance.exports.auth_storage_probe, undefined);
}
console.log(`plain WASM Storage V2 leases unsupported, KV/CAS/tx passed${auth ? "; auth/storage passed" : ""} (${bytes.length} raw bytes)`);
