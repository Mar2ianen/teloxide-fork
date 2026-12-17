//! Extraction entrypoint sharing the exact production predicate body.
//!
//! Standalone compilation checks the source link; extraction and refinement
//! against the Lean specification still require the pinned toolchain.

#[path = "../../crates/teloxide-storage/src/scope_validity.rs"]
mod scope_validity;

pub fn model_scope_valid(scope: &str) -> bool {
    scope_validity::scope_is_valid(scope)
}
