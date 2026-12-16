use teloxide_tba_backend_parity::{checkout_root, differences, generate};

#[test]
fn tba_backend_reproduces_checked_in_generated_methods() {
    let checkout = checkout_root();
    let rustfmt = std::env::var("RUSTFMT").unwrap_or_else(|_| "rustfmt".into());
    let artifacts = generate(&checkout, &rustfmt).unwrap();
    let changes = differences(&checkout, &artifacts).unwrap();
    assert!(changes.is_empty(), "method generator differences: {changes:?}");
}
