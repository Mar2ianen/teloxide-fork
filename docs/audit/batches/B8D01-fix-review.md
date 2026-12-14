# B8-D01 / B8-D02 — review of fix commit 700ab5b6

Reviewed commit `700ab5b6a6987db10a66a6c018eb88a28f8d0710`
("fix(auth): B8-D01 pre-decode size caps + B8-D02 minimum RSA strength in OIDC loader"):
pre-decode size caps and minimum RSA strength in
`crates/teloxide-auth/src/oidc.rs`. Candidates: `docs/audit/candidates.md`
B8-D01 (JWKS/`id_token` parsed and base64-decoded before any size cap;
token segments uncapped) and B8-D02 (no minimum modulus/exponent sanity).

## Verdict

**accept-with-notes**

The fix is correct and complete for both defects as scoped: every cap
sits before the materialisation it bounds, the effective-bits and
exponent arithmetic is right on all probed boundaries (including
zero/empty degenerates, which reject without panicking), legitimate
2048/4096-bit keys and the pre-existing 3000-byte zero-padding
acceptance still pass, and there is no public entry point that bypasses
the caps. The notes are test-isolation weaknesses (two committed
subcases do not individually discriminate the branch they name) and one
intended strictness choice (a nominally-2048-bit modulus with 2047
effective bits is rejected); none blocks acceptance.

## Findings

### F1. Reproducers discriminate pre-fix (B8-D01, B8-D02)

Verified empirically, not by inspection alone. Method: temporarily
restored the parent (`700ab5b6^`) production code in the worktree,
spliced in only the two new committed tests, and ran them; then ran a
temporary isolated probe test asserting the *undesirable* pre-fix
behaviour. All temporary changes were reverted; `oidc.rs` afterwards
hashes byte-identical to HEAD
(sha256 `cc560e20f7fb91532c7f02d7d76bfc9e95fa88721e50913f83965918fec42d05`).

Pre-fix results:

- Both spliced committed tests **fail** on the parent code, at their
  first assertions (`oversized_inputs_are_capped_before_decode` at the
  9000-byte padding assert; `weak_rsa_parameters_are_rejected` at the
  1024-bit modulus assert).
- Isolated probes confirmed each reproducer individually **constructed /
  verified pre-fix**:
  - 9000 leading zero bytes + real 2048-bit modulus → verifier
    constructs (decoded ~9.25 KB, trimmed, ≤1024-byte cap passed).
  - Oversized JWKS document alone (300 000-char `kid`, normal `n`) →
    constructs (no document cap existed).
  - 1024-bit modulus (`[0xFF; 128]`, top bit set) → constructs. The
    `rsa` 0.10 `PublicKey::new` floor is exactly 1024 bits
    (`MIN_SIZE`), so this case passes downstream validation and only
    the new loader floor rejects it.
  - Validly signed `id_token` with a 20 000-char `name` claim
    (token length > 16 384) → **verifies** pre-fix (no token cap).
- Exponent subcases are **non-discriminating** (note N2): `e=1` and
  `e=4` were already rejected pre-fix by `rsa` 0.10's
  `PublicKey::new` (`e < MIN_PUB_EXPONENT (2)` and even-exponent
  checks). The loader's explicit exponent check is therefore
  defence-in-depth with identical observable behaviour; it does not
  pin a behaviour change. The 1024-bit assert is what discriminates
  the weak-key test.

Mutant: changing the loader floor `modulus_bits < 2048` to `< 1`
kills `weak_rsa_parameters_are_rejected` at the 1024-bit assert
(committed line 575), as claimed. Restored byte-identical (sha256
above).

### F2. Compatibility arithmetic (B8-D01/B8-D02 caps do not reject legitimate inputs)

Base64 URL-safe-no-pad length is `ceil(bytes * 8 / 6)`:

- Pre-existing 3000-byte zero-padding acceptance: 3000 + 256 = 3256
  decoded bytes → 4342 encoded chars < 8192 cap ✓, and the committed
  `jwks_leading_zero_padding_is_trimmed_and_oversize_rejected` test
  (which also verifies a token against the padded key) still passes.
  Document length stays far below 256 KiB ✓.
- Legitimate Telegram-style 2048-bit key, `e=65537`: `n` = 256 bytes →
  342 encoded chars; `e` = 3 bytes → 4 chars (`AQAB`). Both far under
  the 8192/256 caps; effective bits = 2048 ✓. The `rsa` crate's key
  generator sets the top two bits of each prime and only accepts
  products of exactly the requested bit width, so generated 2048-bit
  moduli always have the top bit set — the floor is not flaky for
  test-key generation.
- 4096-bit key: `n` = 512 bytes → 683 encoded chars < 8192; trimmed
  512 ≤ 1024 bytes; 4096 effective bits ≥ 2048 ✓ (also probed directly
  post-fix with a synthetic `[0xFF; 512]` modulus: constructs).
  An 8192-bit modulus (1024 bytes → 1366 chars) likewise fits all caps.
- Boundary probes post-fix (temporary test, run, reverted): encoded
  `n` of exactly 8192 chars (6144 decoded bytes, real modulus
  zero-padded) is accepted; 8194 chars (6145 bytes) is rejected. The
  largest validly signed token ≤ 16 384 bytes verifies; the next byte
  crossing 16 384 is `MalformedInput` — the cap is `>` as intended,
  no off-by-one either way.

### F3. Effective-bits arithmetic (B8-D02)

`modulus_bits = (len-1)*8 + (8 - top_byte.leading_zeros())` on the
trimmed modulus is exact effective bit length. Probed post-fix:

- 256 bytes, top byte `0x80`/`0xFF` → 2048 bits, accepted ✓.
- 256 bytes, top byte `0x7F` → 2047 bits, **rejected** (note N1).
- All-zero `n` (256 zero bytes): trimming yields `[0]`;
  `leading_zeros() = 8` gives 0 bits, rejected — no panic, no
  underflow (the `len-1` term is 0, and `n_trimmed[0]` exists because
  the non-empty check runs first) ✓.
- Empty encoded `n`/`e` (`""`): decoded slice is empty, trimmed slice
  is empty, rejected by the pre-existing `is_empty` guard before any
  indexing ✓ (probed: Err, no panic).
- Caps interaction is coherent: encoded cap bounds decode allocation
  (8192 chars → ≤6144 bytes), trimmed cap bounds the constructed key
  (≤1024 bytes = 8192 bits, matching `rsa`'s own maximum).

Note N1 (intended strictness, accepted): a nominally "2048-bit" modulus
whose top byte is `< 0x80` (2047 effective bits) is rejected.
Cryptographically 2047 vs 2048 bits is a negligible (~2× factoring
work) difference, and conforming generators (including `rsa` and
Telegram's published keys) produce exact-width moduli, so this is a
defensible reading of "≥2048 effective bits". The residual risk is
purely compatibility: a rare legitimately published 2047-bit modulus
would be refused. If such a key ever appears in the wild, relaxing to
a byte-length floor (≥256 bytes) would be the follow-up; not blocking.

### F4. Exponent sanity (B8-D02)

`exponent_too_small = len==1 && byte < 3` on the *trimmed* exponent,
plus last-byte-even rejection, is correct for all representations.
Probed post-fix against a real 2048-bit modulus:

- `e=3` (`[3]`) accepted; `e=65537` (`[01 00 01]`) accepted ✓.
- `e=1`, `e=2`, `e=0` rejected; even multi-byte `e=65538`
  (`[01 00 02]`) rejected ✓.
- Leading-zero path: `[0,0,3]` trims to `[3]` → accepted;
  `[0,1]` trims to `[1]` → rejected; `[0,0,1,0,1]` trims to 65537 →
  accepted; `[0,2]` trims to `[2]` → rejected ✓.
- Trimmed length ≥ 2 with odd last byte implies value ≥ 257, so the
  single-byte `< 3` test is complete; no unsigned encoding of
  0/1/2 escapes it.

Note N2 (test quality, non-blocking): as established in F1, the
`e=1`/even asserts in `weak_rsa_parameters_are_rejected` would also
pass on the parent code because `rsa::PublicKey::new` rejects those
exponents. Mutating only the loader's exponent branch (leaving the
`rsa` check) would keep the test green, so the loader branch itself is
unpinned. Behaviour is correct either way — the loader check is
explicit defence-in-depth — but a future `rsa` change could silently
rely on it. Optional follow-up: pin the loader branch by asserting the
error originates pre-construction, or accept the redundancy knowingly.

### F5. No bypass paths (B8-D01)

- JWKS: the 256 KiB document cap (`oidc.rs:134`) precedes
  `serde_json::from_str` (line 138); the 8192/256-char encoded caps
  (line 161) precede both `b64url_decode` calls (lines 169–170).
  Within the document cap, parse allocation is bounded by input size,
  and the ≤32-key check follows.
- `id_token`: the 16 KiB cap (lines 223–225) is the first statement of
  `verify_id_token`, before segment splitting and before the header
  base64 decode (line 232). Header, signature and claims decodes are
  therefore all bounded by 16 KiB total.
- Public surface (grep of `pub fn` in `oidc.rs`): `new` delegates to
  `with_leeway` (the only constructor; fields are private, no
  `Deserialize`/`Default` for the verifier, `Clone` only clones an
  already-validated value); `verify_id_token` is capped as above; the
  `IdentityProvider` trait `verify` delegates to `verify_id_token`.
  Crate-wide grep shows no other callers or constructors of
  `TelegramOidcVerifier` outside `oidc.rs` tests and the `lib.rs`
  re-export. No alternate decoding path for JWKS/token material
  exists (`b64url_decode` call sites are exactly lines 169–170, 232,
  243, 251 — all post-cap).
- Out of scope, noted for completeness: `issuer`/`client_id`/
  `expected_nonce` strings carry no length cap, but they are
  caller-supplied configuration, not parsed wire input; they are not
  a B8-D01 bypass.

Note N3 (test quality, non-blocking): in
`oversized_inputs_are_capped_before_decode`, the whole-document
subcase clones the already-9000-byte-padded document, so the
encoded-`n` cap alone makes it Err — removing the 256 KiB document
cap would not fail that assert. The document cap is verified by code
inspection (line 134, before parse) and by the reviewer's isolated
pre-fix probe (F1), but it has no isolated committed pin. Optional
follow-up: split the subcase (oversized field, normal `n`).

### F6. Scope of diff

`git show 700ab5b6` touches only `crates/teloxide-auth/src/oidc.rs`
(90 lines: 3 caps, strength check, 2 tests) and the two `defects.md`
status lines. No API/signature changes; error variant/message style
matches the module (`MalformedInput` with a static tag). Caps fail
closed with the same error tag used for other bounds violations.

## Test runs

All cargo runs with `TMPDIR=$PWD/target/tmp` in the audit worktree.

| Command | Result |
|---|---|
| `cargo test -p teloxide-auth --features oidc --lib oidc` | PASS — 11/11 (run twice: at HEAD and after all mutant/probe restores) |
| `cargo test -p teloxide-auth --all-features --lib` | PASS — 51/51 |
| `cargo clippy -p teloxide-auth --all-features --all-targets -- -D warnings` | PASS — clean |
| Mutant `modulus_bits < 2048` → `< 1`, then `weak_rsa_parameters_are_rejected` | FAIL as expected at the 1024-bit assert (line 575); restored, sha256 matches HEAD blob |
| Parent code (`700ab5b6^` production + spliced committed tests) | FAIL as expected: both new tests fail at their first asserts |
| Temporary pre-fix probe (9000-pad, 300k-kid doc, 1024-bit, `e=1`/`e=4`, 20k-name token) | PASS as designed: first three + token accepted pre-fix; `e=1`/`e=4` already Err via `rsa` |
| Temporary post-fix boundary probe (2047/2048/4096-bit, all-zero/empty `n`/`e`, exponent leading-zero cases, 8192/8194-char `n`, exact 16 384-byte token boundary) | PASS — all expectations met; probe reverted, sha256 matches HEAD blob |

Evidence boundary: `rsa` 0.10 validation behaviour (`MIN_SIZE = 1024`,
`MIN_PUB_EXPONENT = 2`, even-exponent and exact-width generation) was
read from the vendored registry source in `~/.cargo/registry` for
`rsa-0.10.0` (the version pinned in `Cargo.lock`). No network access
was used; Telegram's live JWKS was not fetched — compatibility for
Telegram-style keys is established by the generated-key tests and the
arithmetic in F2.

**Final: accept-with-notes** (N1 strict 2047-bit refusal — intended;
N2 exponent branch unpinned vs `rsa` validation; N3 document-cap
subcase not isolated in the committed test).
