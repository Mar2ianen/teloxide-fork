#[path = "v2.rs"]
mod v2;

lean_rust::lean! {
    #[lean(imports = ["Spec.Scopes"])]
    pub mod scope_spec;
    r#"
    open Aeneas Aeneas.Std

    def scope_valid (s : Slice U8) : Bool :=
      TeloxideAuth.Scopes.scopeValid s

    def scoped_key_valid (s : Slice U8) : Bool :=
      TeloxideAuth.Scopes.scopedKeyValid s
    "#
}

/// Model of `teloxide_storage::v2::Scope::new` validity (production
/// source symlinked above). No domain restriction: the byte-level spec
/// is claimed equivalent for all inputs (allowed set is ASCII-only, so
/// any non-ASCII scalar invalidates in both).
#[lean_rust::model(refines = scope_spec::scope_valid, check = false)]
pub fn model_scope_valid(s: &str) -> bool {
    v2::Scope::new(s).is_ok()
}

/// Model of `teloxide_storage::v2::ScopedKey::new` validity.
/// Domain-restricted to ASCII inputs (`requires`): control-char
/// classification beyond ASCII is Unicode-table territory and stays
/// outside this refinement boundary.
#[lean_rust::model(
    refines = scope_spec::scoped_key_valid,
    requires = "TeloxideAuth.Scopes.asciiBytes",
    check = false
)]
pub fn model_scoped_key_valid(k: &str) -> bool {
    v2::ScopedKey::new(v2::Scope::new("ns").unwrap(), k.to_owned()).is_ok()
}
