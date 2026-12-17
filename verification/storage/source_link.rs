//! Extraction entrypoint sharing the exact production predicate body.
//!
//! Standalone compilation checks the source link; extraction and refinement
//! against the Lean specification still require the pinned toolchain.

#[path = "../../crates/teloxide-storage/src/scope_validity.rs"]
mod scope_validity;

pub fn model_scope_valid(scope: &str) -> bool {
    scope_validity::scope_is_valid(scope)
}

/// Exact production byte predicate; the UTF-8 conversion in the string
/// wrapper is not part of this extraction obligation.
pub fn model_scope_bytes_valid(bytes: &[u8]) -> bool {
    scope_validity::scope_bytes_are_valid(bytes)
}

#[cfg(test)]
mod tests {
    use super::{model_scope_bytes_valid, model_scope_valid};

    fn previous(bytes: &[u8]) -> bool {
        (1..=128).contains(&bytes.len())
            && bytes[0].is_ascii_alphanumeric()
            && bytes[bytes.len() - 1].is_ascii_alphanumeric()
            && bytes
                .iter()
                .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
    }

    #[test]
    fn every_byte_and_edge_matches_the_previous_predicate() {
        for b in 0..=u8::MAX {
            for bytes in [[b, b'A', b'A'], [b'A', b, b'A'], [b'A', b'A', b], [b, b, b]] {
                assert_eq!(model_scope_bytes_valid(&bytes), previous(&bytes), "{bytes:?}");
            }
            assert_eq!(model_scope_bytes_valid(&[b]), previous(&[b]), "{b}");
        }
    }

    #[test]
    fn lengths_and_utf8_string_adapter_match_the_previous_predicate() {
        for len in [0, 1, 2, 127, 128, 129, 200] {
            for ch in ['A', '1', '_', '-', 'é', '中', '🦊', '\0'] {
                let text: String = std::iter::repeat(ch).take(len).collect();
                for text in [text.clone(), format!("A{text}Z")] {
                    assert_eq!(model_scope_valid(&text), previous(text.as_bytes()), "{text:?}");
                }
            }
        }
    }
}
