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
