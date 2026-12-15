//! Check-only parity gate: the tba-schema teloxide backend
//! (`tba_schema::teloxide_backend`), fed this crate's canonical IR
//! (`src/codegen/bot_api_ir.json`) and compatibility profile
//! (`src/codegen/schema_overrides.json`), must reproduce every
//! checked-in generated file byte-for-byte after the pinned
//! rustfmt (`RUSTFMT` env, as teloxide's own `reformat` uses).
//! This is the migration harness for switching production
//! generation to the tba backend: while it passes, either
//! generator can be deleted with zero artifact churn.

use std::fs;
use std::path::PathBuf;

#[test]
fn tba_backend_reproduces_checked_in_generated_files() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let rustfmt = std::env::var("RUSTFMT").unwrap_or_else(|_| "rustfmt".to_string());
    let toml = root.join("../../rustfmt.toml");
    let ir_text = fs::read_to_string(root.join("src/codegen/bot_api_ir.json")).unwrap();
    let overrides_text = fs::read_to_string(root.join("src/codegen/schema_overrides.json")).unwrap();

    let doc = tba_schema::contract::parse_teloxide_ir(&ir_text).expect("teloxide IR adapts");
    let contract = tba_schema::contract::resolve(&doc).expect("adapted IR resolves");
    let profile =
        tba_schema::teloxide_backend::parse_profile(&overrides_text).expect("profile parses");
    let (schema, fallbacks) =
        tba_schema::teloxide_backend::get_schema(&contract, &profile).expect("schema builds");
    assert!(
        fallbacks.is_empty(),
        "teloxide backend fallbacks on pinned inputs: {fallbacks:?}"
    );

    let mut diffs = Vec::new();
    let check = |rel: &str, ours: String, diffs: &mut Vec<String>| {
        let expected = fs::read_to_string(root.join(rel)).unwrap_or_default();
        if ours != expected {
            diffs.push(rel.to_string());
        }
    };

    check(
        "src/payloads/setters.rs",
        tba_schema::teloxide_backend::generate_setters_contents(&schema, &rustfmt, &toml),
        &mut diffs,
    );
    let existing_mods = fs::read_to_string(root.join("src/payloads.rs")).unwrap();
    check(
        "src/payloads.rs",
        tba_schema::teloxide_backend::generate_payload_mods_contents(
            &schema,
            &existing_mods,
            &rustfmt,
            &toml,
        ),
        &mut diffs,
    );
    for (name, contents) in
        tba_schema::teloxide_backend::payloads::generate_payload_files(&schema, &rustfmt, &toml)
    {
        check(&format!("src/payloads/{name}"), contents, &mut diffs);
    }
    let existing_requester = fs::read_to_string(root.join("src/requests/requester.rs")).unwrap();
    check(
        "src/requests/requester.rs",
        tba_schema::teloxide_backend::requester::generate_requester_methods_contents(
            &schema,
            &existing_requester,
            &rustfmt,
            &toml,
        ),
        &mut diffs,
    );
    let existing_macros = fs::read_to_string(root.join("src/local_macros.rs")).unwrap();
    check(
        "src/local_macros.rs",
        tba_schema::teloxide_backend::requester::generate_requester_forward_contents(
            &schema,
            &existing_macros,
            &rustfmt,
            &toml,
        ),
        &mut diffs,
    );
    check(
        "src/codegen/schema_check/rust_types_check_tests.rs",
        tba_schema::teloxide_backend::types_check::generate_types_check_contents(
            &contract, &rustfmt, &toml,
        ),
        &mut diffs,
    );

    assert!(
        diffs.is_empty(),
        "tba teloxide backend generated-file diffs vs checked-in tree: {diffs:?}"
    );
}
