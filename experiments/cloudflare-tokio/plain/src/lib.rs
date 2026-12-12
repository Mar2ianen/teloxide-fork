//! Plain WASM control: execute a portable Teloxide auth function, not Tokio networking.

#[no_mangle]
pub extern "C" fn auth_scopes_probe() -> u32 {
    let normalized = teloxide_auth::normalize_scopes("send read send");
    u32::from(
        normalized == "read send"
            && teloxide_auth::scope_allows(&normalized, "send")
            && !teloxide_auth::scope_allows(&normalized, "admin"),
    )
}
