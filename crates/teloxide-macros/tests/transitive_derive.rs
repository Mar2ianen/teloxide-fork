//! #535 regression fixture: using the `BotCommands` derive through a
//! re-exporting middle crate, without a direct `teloxide` dependency,
//! must fail with the macro's diagnostic naming the missing direct
//! dependency — not with misleading `E0433` errors about `::teloxide`
//! paths suggesting `std` items.
//!
//! The fixture crates live in `tests/transitive/` (`mid` re-exports
//! the derive and depends on teloxide; `user` depends only on `mid`).
//! They are not workspace members; this test builds `user` with cargo
//! in offline mode, sharing the workspace target directory.

use std::{path::PathBuf, process::Command};

#[test]
fn transitive_only_derive_fails_with_direct_dependency_diagnostic() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let user_manifest = manifest_dir.join("tests/transitive/user/Cargo.toml");
    // crates/teloxide-macros -> repo root target dir (shared artifacts,
    // so this stays cheap after the workspace itself has been built).
    let target_dir = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| manifest_dir.join("../../target"));

    // No `--locked`: the fixture lockfile is not committed (any future
    // dependency bump would silently stale it and fail this test on lock
    // errors instead of the diagnostic). Resolution is offline against
    // the local registry cache and writes its lock into the gitignored
    // fixture directory.
    let output = Command::new(env!("CARGO"))
        .args(["check", "--offline", "--manifest-path"])
        .arg(&user_manifest)
        .env("CARGO_TARGET_DIR", &target_dir)
        .output()
        .expect("cargo check must run");

    assert!(
        !output.status.success(),
        "transitive-only derive usage must fail to compile:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("direct `teloxide` dependency"),
        "diagnostic must name the missing direct dependency:\n{stderr}"
    );
}
