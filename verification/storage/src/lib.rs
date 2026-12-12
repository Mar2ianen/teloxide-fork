#[path = "identity.rs"]
mod identity;

mod error;

lean_rust::lean! {
    #[lean(imports = ["Spec.Scopes"])]
    pub mod scope_spec;
    r#"
    open Aeneas Aeneas.Std

    def scope_allows (granted : Slice U8) (required : Slice U8) : Bool :=
      TeloxideAuth.Scopes.scopeAllows granted required

    "#
}

/// Model of `teloxide_auth::identity::scope_allows` (production source
/// symlinked above). Domain restriction (ASCII inputs) is stated in the
/// Lean spec's `requires` assumptions: see Spec/Scopes.lean.
#[lean_rust::model(
    refines = scope_spec::scope_allows,
    requires = "TeloxideAuth.Scopes.asciiTokens",
    check = false
)]
pub fn model_scope_allows(granted: &str, required: &str) -> bool {
    identity::scope_allows(granted, required)
}
