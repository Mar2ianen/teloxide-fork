/-
  Declarative specification of OAuth scope-string handling.

  Scope strings are whitespace-separated token lists (`read write`). This
  file defines the intended semantics without referring to the production
  algorithm (Rust `str::split_whitespace`, sort/dedup via `Vec`):

  * a token is a maximal run of non-whitespace bytes;
  * `scopeAllows` holds iff no specific scope is required, or the exact
    required token occurs in the granted token list (token-exact, never
    substring);
  * `normalizeScopes` sorts tokens bytewise, deduplicates, and joins
    them with single spaces.

  Domain boundary: the equivalence with the Rust implementation is only
  claimed for ASCII inputs (`asciiTokens`). Rust `split_whitespace` splits
  on Unicode whitespace; on ASCII inputs the Unicode and ASCII whitespace
  sets coincide, and byte-wise token equality coincides with `str`
  equality. Non-ASCII behavior remains covered by Rust tests, not proofs.
-/
import Aeneas
import Spec.AxiomAudit

open Aeneas Aeneas.Std

namespace TeloxideAuth.Scopes

/-- ASCII whitespace bytes: space, tab, LF, CR, VT, FF. -/
def isAsciiWhitespace (b : U8) : Bool :=
  b == 0x20#u8 || b == 0x09#u8 || b == 0x0A#u8 || b == 0x0D#u8 || b == 0x0B#u8 ||
    b == 0x0C#u8

/-- Every byte of the slice is ASCII. -/
def asciiBytes (s : Slice U8) : Prop :=
  ∀ b ∈ s.val, b.val < 128

/-- Domain precondition for the scope refinements: both inputs ASCII. -/
def asciiTokens (granted required : Slice U8) : Prop :=
  asciiBytes granted ∧ asciiBytes required

/-- Maximal non-whitespace runs, in order, no empty tokens
(structural recursion with a reversed-token accumulator). -/
def tokensGo : List U8 → List U8 → List (List U8) → List (List U8)
  | [], cur, acc => if cur.isEmpty then acc.reverse else (cur.reverse :: acc).reverse
  | b :: bs, cur, acc =>
    if isAsciiWhitespace b then
      tokensGo bs [] (if cur.isEmpty then acc else cur.reverse :: acc)
    else
      tokensGo bs (b :: cur) acc

def tokens (s : List U8) : List (List U8) :=
  tokensGo s [] []

/-- Token-exact scope check: empty requirement always passes; otherwise
the required token must occur verbatim in the granted token list. -/
def scopeAllows (granted required : Slice U8) : Bool :=
  required.val.isEmpty || (tokens granted.val).contains required.val

/-- Join token lists with a single ASCII space between tokens. -/
def intercalateSpace : List (List U8) → List U8
  | [] => []
  | [t] => t
  | t :: ts => t ++ [0x20#u8] ++ intercalateSpace ts

/-- Bytewise lexicographic order on token byte lists. -/
def lexLe : List U8 → List U8 → Bool
  | [], _ => true
  | _ :: _, [] => false
  | a :: restA, b :: restB =>
    if a < b then true else if a > b then false else lexLe restA restB

/-- Sort bytewise, deduplicate, join with single spaces.
Unmodeled this increment: Aeneas cannot translate the production
`sort_unstable` body, so no refinement obligation is registered yet. -/
def normalizeScopes (scopes : Slice U8) : List U8 :=
  intercalateSpace ((tokens scopes.val).mergeSort lexLe |>.dedup)

end TeloxideAuth.Scopes
