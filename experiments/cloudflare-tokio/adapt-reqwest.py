"""Opt Emscripten into Reqwest's existing JS Fetch client, after archive verification."""

from pathlib import Path
import re
import sys

ROOT = Path(sys.argv[1])
# rustfmt places the same cfg across lines in a few of the error constructors.
any_os = re.compile(r'any\(\s*target_os = "unknown",\s*target_os = "none"\s*\)')

expected_files = {
    "Cargo.toml": 48,
    "src/lib.rs": 2,
    "src/util.rs": 3,
    "src/error.rs": 18,
}
for name, expected in expected_files.items():
    path = ROOT / name
    original = path.read_text()
    changed, count = any_os.subn(
        'any(target_os = "unknown", target_os = "none", target_os = "emscripten")',
        original,
    )
    if count != expected:
        raise SystemExit(f"{name}: expected {expected} exact wasm selector sites, found {count}")
    path.write_text(changed)

# Leave the Worker entrypoint export named "fetch". In Emscripten's JS
# module, a bare import of global fetch reserves that identifier and the
# generated wasm-bindgen export becomes "fetch2", which worker-build does
# not register as an event handler.
client = ROOT / "src/wasm/client.rs"
source = client.read_text()
old = '#[wasm_bindgen(js_name = fetch)]'
new = '#[wasm_bindgen(js_namespace = globalThis, js_name = fetch)]'
if source.count(old) != 1:
    raise SystemExit("reqwest client: expected exactly one bare fetch import")
client.write_text(source.replace(old, new))

# Core also enables response streaming. wasm-streams 0.5 does not pass
# the pinned wasm-bindgen's unwind-safety checks; align with workers-rs.
manifest = ROOT / "Cargo.toml"
source = manifest.read_text()
changed, count = re.subn(r'(\.dependencies\.wasm-streams\]\nversion = )"0\.5"', r'\1"=0.7.1"', source)
if count != 1:
    raise SystemExit("reqwest Cargo.toml: expected one wasm-streams 0.5 dependency")
manifest.write_text(changed)

# A host exception's free-form text can contain the bot token from its URL.
# Preserve Reqwest's own timeout signal without storing arbitrary JS text.
error = ROOT / "src/error.rs"
source = error.read_text()
old = '        format!("{js_val:?}").into()'
new = '''        #[cfg(target_os = "emscripten")]
        {
            if js_val.as_string().as_deref() == Some("reqwest::errors::TimedOut") {
                Box::new(TimedOut)
            } else {
                "host Fetch failed".into()
            }
        }
        #[cfg(not(target_os = "emscripten"))]
        format!("{js_val:?}").into()'''
if source.count(old) != 1:
    raise SystemExit("reqwest: expected one JS exception formatter")
error.write_text(source.replace(old, new))

# A Worker host can ignore an AbortSignal while a Fetch promise is pending
# (the local outbound-service fixture reproduces this). Drive the same
# deadline on hosted Tokio so the wait itself cannot outlive the timeout.
manifest = ROOT / "Cargo.toml"
with manifest.open("a") as out:
    out.write('''

[target.'cfg(target_os = "emscripten")'.dependencies.tokio]
version = "1"
default-features = false
features = ["time"]
''')
source = client.read_text()
old = '''    let js_resp = super::promise::<web_sys::Response>(p)
        .await
        .map_err(|error| {'''
new = '''    let pending = super::promise::<web_sys::Response>(p);
    #[cfg(target_os = "emscripten")]
    let response = match req.timeout().copied() {
        Some(limit) => tokio::time::timeout(limit, pending)
            .await
            .map_err(|_| crate::error::request(crate::error::TimedOut))?,
        None => pending.await,
    };
    #[cfg(not(target_os = "emscripten"))]
    let response = pending.await;
    let js_resp = response
        .map_err(|error| {'''
if source.count(old) != 1:
    raise SystemExit("reqwest: expected one awaited Fetch promise")
source = source.replace(old, new)
old = '            if error.to_string() == "JsValue(\\\"reqwest::errors::TimedOut\\\")" {'
# The owned AbortGuard is only aborted by the request's deadline while
# Fetch is pending. Workerd may normalize the JS rejection to AbortError.
new = """            #[cfg(target_os = "emscripten")]
            if abort.signal().aborted() {
                return crate::error::TimedOut.into();
            }
""" + old
if source.count(old) != 1:
    raise SystemExit("reqwest: expected one timeout exception classifier")
client.write_text(source.replace(old, new))
error = ROOT / "src/error.rs"
with error.open("a") as out:
    out.write('''

// The isolated Teloxide adapter uses this for an end-to-end deadline
// that also covers reading the response body.
#[cfg(target_os = "emscripten")]
#[doc(hidden)]
pub fn workers_timeout() -> Error {
    request(TimedOut)
}
''')
root = ROOT / "src/lib.rs"
with root.open("a") as out:
    out.write('''
#[cfg(target_os = "emscripten")]
#[doc(hidden)]
pub use error::workers_timeout;
''')
