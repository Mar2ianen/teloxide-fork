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
    v2::scope_is_valid(s)
}
