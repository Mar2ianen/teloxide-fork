// This lane imports the shipped Rust harness, not a copied predicate.
#[path = "../../storage/source_link.rs"]
mod production;

lean_rust::lean! {
    #[lean(imports = ["Aeneas"])]
    pub mod scope_spec;
    r#"
    open Aeneas Aeneas.Std

    def asciiAlnum (b : U8) : Bool :=
      (48 ≤ b.val ∧ b.val ≤ 57) || (65 ≤ b.val ∧ b.val ≤ 90) ||
        (97 ≤ b.val ∧ b.val ≤ 122)

    def punctuation (b : U8) : Bool :=
      [45, 46, 58, 95].contains b.val

    def scope_valid (s : Slice U8) : Bool :=
      (1 ≤ s.val.length && s.val.length ≤ 128) &&
        s.val.all (fun b => asciiAlnum b || punctuation b) &&
        s.val.head?.any asciiAlnum && s.val.getLast?.any asciiAlnum
    "#
}

/// Creates a refinement obligation for the shipped (current) Rust body.
/// No semantic axioms or copied legacy proof are installed by this probe.
#[lean_rust::model(refines = scope_spec::scope_valid, check = false)]
pub fn model_scope_bytes_valid(bytes: &[u8]) -> bool {
    production::model_scope_bytes_valid(bytes)
}
