//! GOAL #376 Kani pilot: bounded verification of production numeric
//! leaf helpers (symlinked, source-linked — never copied or rewritten).
//!
//! Run (requires `cargo kani setup` once), from this directory:
//! - Positive suite (must exit 0): `cargo kani --default-unwind 16`
//!   (the bound is needed: slice-window iteration at the default
//!   unwind explodes).
//! - Negative control (must FAIL verification, exit non-zero):
//!   `cargo kani --default-unwind 16 --features negative-control
//!   --harness mutant_checked_add_wraps`. The `negative-control`
//!   feature (default off) gates only the harness-local mutant proof
//!   below, so the positive suite stays green standalone.
//!
//! Symlink portability: the six leaf sources under `src/` are git
//! symlinks (mode 120000) to production files. This needs a Unix
//! checkout (or `core.symlinks=true` on Windows), and archives/tarballs
//! of the tree must preserve symlinks, otherwise the links dangle or
//! materialize as text files and the proofs no longer run against
//! production source.
//!
//! Measured 2026-12-15 (Kani 0.68.0, CBMC 6.11.0): all 7 production
//! proofs SUCCESS (star offset, percentage, scheduler policy, both
//! utf16 lookups bounded to <=4 boundaries, ChatId lossless try_from,
//! ChatId to_bare ranges). The mutant proof FAILS as designed
//! (non-vacuity): check `proofs::mutant_checked_add_wraps.assertion.2`
//! reports "assertion failed: got == expected".
//!
//! Scope and honesty notes:
//! - Toolchain: Kani 0.68.0 bundles nightly-2026-08-21, which differs
//!   from the repo-pinned nightly-2026-04-01 and from MSRV 1.94 by
//!   design. Correspondence rests on source identity (symlinks), not
//!   on the same compiler. This crate changes no MSRV or semantics.
//! - Lean overlap is per leaf: utf16_offset, star_offset,
//!   percentage_policy, and outbound_scheduler_policy already have
//!   obligations among the 45 in
//!   `verification/utf16/expected-obligations.toml`; the ChatId
//!   `try_from`/`to_bare` proofs are Kani-only new domain (no Lean
//!   obligation covers them). This pilot measures Kani cost against
//!   the Lean evidence for the overlapping leaves.
//! - Unsupported here: serde formats, tokio clocks/atomics, TopicId
//!   (no production function exists to verify — field width only).
//! - Approval provenance: GOAL #376 in the teloxide-0.21 pack plus the
//!   maintainer's explicit order to execute every GOAL in that pack
//!   constitutes the prior approval for this new verification domain
//!   required by `verification/AGENTS.md`.
//! - Negative control: `mutant_checked_add_wraps` below is a
//!   harness-only copy with `checked_add` replaced by wrapping
//!   arithmetic; its proof must FAIL, demonstrating non-vacuity.
//!   Minimized witness: offset=u32::MAX, page_len=1 (mutant returns
//!   Some(0), the widened spec requires None). It is never compiled
//!   against production code.
//! - Production-source sensitivity (separate from the harness-local
//!   mutant above): in a scratch copy of this crate outside the repo
//!   tree, the symlinked star-offset leaf was replaced by a copy with
//!   `checked_add` changed to `Some(wrapping_add(..))` and the star
//!   proof re-run against it; it FAILS verification
//!   (`proofs::star_offset_matches_widened_spec.assertion.2`,
//!   "assertion failed: got == expected"), the same minimized witness
//!   (offset=u32::MAX, page_len=1). Production sources were not
//!   modified and the scratch copy is not committed.
//! - Cost recommendation (measured): scalar proofs finish in <0.1s;
//!   the utf16 slice proofs dominate (10-24s at <=4 boundaries) and
//!   are already Lean-covered, so Kani is worth keeping only for
//!   cheap scalar conversions like ChatId, not as a slice-proving
//!   alternative.

#[path = "outbound_scheduler_policy.rs"]
mod outbound_scheduler_policy;
#[path = "percentage_policy.rs"]
mod percentage_policy;
#[path = "star_offset.rs"]
mod star_offset;
#[path = "utf16_offset.rs"]
mod utf16_offset;

mod types;

#[cfg(kani)]
mod proofs {
    use super::*;

    #[kani::proof]
    fn star_offset_matches_widened_spec() {
        let offset: u32 = kani::any();
        let page_len: usize = kani::any();
        let got = star_offset::advance_star_transaction_offset(offset, page_len);
        let sum = offset as u128 + page_len as u128;
        let expected = if page_len as u128 <= u32::MAX as u128 && sum <= u32::MAX as u128 {
            Some(sum as u32)
        } else {
            None
        };
        assert_eq!(got, expected);
    }

    /// Negative control (EXPECTED TO FAIL verification): wrapping
    /// instead of checked addition in a harness-local copy of the
    /// helper. Gated behind the default-off `negative-control`
    /// feature; run it alone with `--features negative-control
    /// --harness mutant_checked_add_wraps`. A PASS here would mean
    /// the harness is vacuous.
    #[cfg(feature = "negative-control")]
    #[kani::proof]
    fn mutant_checked_add_wraps() {
        fn mutant(offset: u32, page_len: usize) -> Option<u32> {
            match u32::try_from(page_len) {
                Ok(page_len) => Some(offset.wrapping_add(page_len)),
                Err(_) => None,
            }
        }
        let offset: u32 = kani::any();
        let page_len: u32 = kani::any();
        let got = mutant(offset, page_len as usize);
        let sum = offset as u128 + page_len as u128;
        let expected = if sum <= u32::MAX as u128 {
            Some(sum as u32)
        } else {
            None
        };
        assert_eq!(got, expected);
    }

    #[kani::proof]
    fn percentage_matches_spec() {
        let value: u8 = kani::any();
        assert_eq!(percentage_policy::is_valid(value), value <= 100);
        let expected = if value <= 100 { Some(value) } else { None };
        assert_eq!(percentage_policy::checked_value(value), expected);
    }

    #[kani::proof]
    fn scheduler_policy_matches_spec() {
        let sequence: u64 = kani::any();
        let minimum: u64 = kani::any();
        let expected = if sequence >= minimum {
            Some(sequence - minimum)
        } else {
            None
        };
        assert_eq!(
            outbound_scheduler_policy::shifted_sequence(sequence, minimum),
            expected
        );

        let pending_empty: bool = kani::any();
        let active_permits: usize = kani::any();
        assert_eq!(
            outbound_scheduler_policy::retire_lane(pending_empty, active_permits),
            pending_empty && active_permits == 0
        );

        let remaining_debits: usize = kani::any();
        assert_eq!(
            outbound_scheduler_policy::retire_window(remaining_debits),
            remaining_debits == 0
        );
    }

    #[kani::proof]
    fn utf16_byte_offset_matches_linear_search() {
        // Bounded table: at most 4 strictly increasing boundaries.
        let raw: [(usize, usize); 4] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= 4);
        let boundaries = &raw[..len];
        // Domain assumption (documented): strictly increasing utf16 keys.
        for w in boundaries.windows(2) {
            kani::assume(w[0].0 < w[1].0);
        }
        let utf16: usize = kani::any();
        // Independent spec: linear search.
        let expected = boundaries
            .iter()
            .find(|(b, _)| *b == utf16)
            .map(|(_, byte)| *byte);
        assert_eq!(utf16_offset::byte_offset_in(boundaries, utf16), expected);
    }

    #[kani::proof]
    fn chat_id_try_from_user_is_lossless() {
        let raw: u64 = kani::any();
        let user = super::types::UserId(raw);
        match super::types::ChatId::try_from(user) {
            Ok(chat) => {
                assert!(raw <= i64::MAX as u64, "accepted unrepresentable user id");
                assert_eq!(chat.0 as u128, raw as u128, "conversion must be lossless");
                assert_eq!(chat.as_user(), Some(user));
                assert!(chat.is_user());
            }
            Err(_) => {
                assert!(raw > i64::MAX as u64, "representable user id rejected");
            }
        }
    }

    #[kani::proof]
    fn chat_id_to_bare_matches_peer_ranges() {
        use super::types::chat_id::BareChatId;
        let raw: i64 = kani::any();
        let chat = super::types::ChatId(raw);
        let expected = match raw {
            // Marked group range (-1000000000000 + 1)..=-1
            -999_999_999_999..=-1 => BareChatId::Group((-raw) as u64),
            // Marked channel range
            -1_997_852_516_352..=-1_000_000_000_000 => {
                BareChatId::Channel((-1_000_000_000_000_i64 - raw) as u64)
            }
            0..=1_099_511_627_775 => BareChatId::User(super::types::UserId(raw as u64)),
            _ if raw > 1_099_511_627_775 => BareChatId::User(super::types::UserId(raw as u64)),
            _ => BareChatId::Channel((-1_000_000_000_000_i64 - raw) as u64),
        };
        assert_eq!(chat.to_bare(), expected, "raw={raw}");
    }

    #[kani::proof]
    fn utf16_byte_range_matches_spec() {
        let raw: [(usize, usize); 4] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= 4);
        let boundaries = &raw[..len];
        for w in boundaries.windows(2) {
            kani::assume(w[0].0 < w[1].0);
        }
        let offset: usize = kani::any();
        let length: usize = kani::any();
        let expected = if length == 0 {
            None
        } else if let Some(end) = offset.checked_add(length) {
            let lookup = |needle: usize| {
                boundaries
                    .iter()
                    .find(|(b, _)| *b == needle)
                    .map(|(_, byte)| *byte)
            };
            match (lookup(offset), lookup(end)) {
                (Some(start), Some(stop)) => Some((start, stop)),
                _ => None,
            }
        } else {
            None
        };
        assert_eq!(
            utf16_offset::byte_range_in(boundaries, offset, length),
            expected
        );
    }
}
