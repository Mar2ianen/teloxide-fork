//! Compile the public derive as a downstream crate without adding a UI-test
//! dependency.

use std::{
    fs,
    path::PathBuf,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn rejects_ambiguous_prefixed_command_names_at_the_conflicting_source() {
    let source = include_str!("fixtures/command-collisions.rs");
    let macro_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let fixture = Fixture(std::env::temp_dir().join(format!(
        "telorite-command-collisions-{}-{}",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos(),
    )));
    fs::create_dir(&fixture.0).unwrap();
    fs::create_dir(fixture.0.join("src")).unwrap();
    fs::create_dir_all(fixture.0.join("runtime/src")).unwrap();

    // All declarations must fail before emitting any reference to the runtime.
    // The empty dependency exercises the actual crate resolver without compiling
    // the complete SDK or allowing an unrelated missing-crate error to pass.
    fs::write(
        fixture.0.join("Cargo.toml"),
        format!(
            "[package]\nname = \"command-collision-fixture\"\nversion = \"0.0.0\"\nedition = \
             \"2021\"\n[workspace]\n[dependencies]\ntelorite = {{ path = \"runtime\" \
             }}\ntelorite-macros = {{ path = {:?} }}\n",
            macro_root.to_str().unwrap()
        ),
    )
    .unwrap();
    fs::write(
        fixture.0.join("runtime/Cargo.toml"),
        "[package]\nname = \"telorite\"\nversion = \"0.0.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(fixture.0.join("runtime/src/lib.rs"), "").unwrap();
    fs::write(fixture.0.join("src/main.rs"), source).unwrap();

    // Never share the parent Cargo lock or interpret a relative parent
    // target path from the test runner's different working directory.
    let target_dir = fixture.0.join("target");
    let output = Command::new(env!("CARGO"))
        .args(["check", "--offline", "--color", "never"])
        .arg("--manifest-path")
        .arg(fixture.0.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", target_dir)
        .output()
        .expect("cargo check must run");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "all colliding derives must fail");
    let mut cases = 0;
    for (index, line) in source.lines().enumerate() {
        let Some((_, expected)) = line.split_once("// diagnostic: ") else { continue };
        cases += 1;
        let location = format!("src/main.rs:{}:", index + 1);
        assert!(
            stderr.match_indices(&format!("error: {expected}\n")).any(|(start, _)| {
                stderr[start..].lines().nth(1).is_some_and(|line| line.contains(&location))
            }),
            "missing diagnostic {expected:?} on {location}\n{stderr}"
        );
    }
    assert_eq!(cases, 8);
}
