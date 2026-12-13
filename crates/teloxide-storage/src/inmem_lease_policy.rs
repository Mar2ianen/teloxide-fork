/// Bare Wasm's std does not expose a monotonic clock. Emscripten and WASI
/// are not bare Wasm, even though their target family is also Wasm.
pub(crate) const fn admits_leases(wasm_family: bool, unknown_os: bool) -> bool {
    !(wasm_family && unknown_os)
}
