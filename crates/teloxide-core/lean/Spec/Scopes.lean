/-
  Declarative specification of storage scope/key validation.

  Scopes are 1..=128 bytes of ASCII alphanumerics plus `_`, `-`, `.`, `:`,
  not starting or ending with a punctuation byte. Keys are 1..=512 bytes
  without ASCII control bytes. This file defines the intended predicate
  without referring to the production implementation (char scans).

  Boundaries:
  * `scopeValid` is claimed equivalent on ALL inputs: the allowed set is
    ASCII-only, so any non-ASCII scalar (whose UTF-8 bytes are all
    >= 0x80, hence disallowed) invalidates in both formulations, and the
    punctuation edge bytes are single-byte ASCII.
  * `scopedKeyValid` equivalence is claimed only on ASCII inputs
    (`asciiBytes`): beyond ASCII, control classification depends on
    Unicode tables outside this spec.
-/
import Aeneas
import Spec.AxiomAudit

open Aeneas Aeneas.Std

namespace TeloxideAuth.Scopes

/-- Every byte of the slice is ASCII. -/
def asciiBytes (s : Slice U8) : Prop :=
  ∀ b ∈ s.val, b.val < 128

/-- Domain precondition for the scoped-key refinement. -/
def asciiTokens (scopes : Slice U8) : Prop :=
  asciiBytes scopes

/-- Byte allowed in a scope: ASCII alphanumeric or `_ - . :`. -/
def allowedScopeByte (b : U8) : Bool :=
  (48 ≤ b.val ∧ b.val ≤ 57) || (65 ≤ b.val ∧ b.val ≤ 90) ||
    (97 ≤ b.val ∧ b.val ≤ 122) || b.val == 95 || b.val == 45 || b.val == 46 ||
    b.val == 58

/-- Punctuation bytes that may not lead or trail a scope. -/
def punctByte (b : U8) : Bool :=
  b.val == 95 || b.val == 45 || b.val == 46 || b.val == 58

/-- First byte is not punctuation (vacuously true when empty). -/
def firstOk (l : List U8) : Bool :=
  match l.head? with
  | some b => !(punctByte b)
  | none => true

/-- Last byte is not punctuation (vacuously true when empty). -/
def lastOk (l : List U8) : Bool :=
  match l.getLast? with
  | some b => !(punctByte b)
  | none => true

/-- Scope validity: length 1..=128, all bytes allowed, edges clean. -/
def scopeValid (s : Slice U8) : Bool :=
  (1 ≤ s.val.length && s.val.length ≤ 128) && s.val.all allowedScopeByte &&
    firstOk s.val && lastOk s.val

/-- ASCII control bytes: < 0x20 or 0x7F. Note: production
`char::is_control` also rejects C1 controls U+0080..=U+009F, whose
UTF-8 bytes (>= 0x80) this byte predicate would accept; that is why
the equivalence below is claimed only on ASCII inputs. -/
def controlByte (b : U8) : Bool :=
  b.val < 0x20 || b.val == 0x7F

/-- Scoped-key validity (ASCII domain): length 1..=512, no controls.
Spec definition only: no refinement obligation, oracle, or
differential coverage yet (follow-up increment). -/
def scopedKeyValid (s : Slice U8) : Bool :=
  (1 ≤ s.val.length && s.val.length ≤ 512) && s.val.all (fun b => !(controlByte b))

/-- Token-exact scope membership (used by the auth grants domain). -/
def isAsciiWhitespace (b : U8) : Bool :=
  b == 0x20#u8 || b == 0x09#u8 || b == 0x0A#u8 || b == 0x0D#u8 || b == 0x0B#u8 ||
    b == 0x0C#u8

/-- Maximal non-whitespace runs, in order, no empty tokens. -/
def tokensGo : List U8 → List U8 → List (List U8) → List (List U8)
  | [], cur, acc => if cur.isEmpty then acc.reverse else (cur.reverse :: acc).reverse
  | b :: bs, cur, acc =>
    if isAsciiWhitespace b then
      tokensGo bs [] (if cur.isEmpty then acc else cur.reverse :: acc)
    else
      tokensGo bs (b :: cur) acc

def tokens (s : List U8) : List (List U8) :=
  tokensGo s [] []

/-- Token-exact scope check definition (spec side only: future auth
increment, no production counterpart or obligation yet — see PR body). -/
def scopeAllows (granted required : Slice U8) : Bool :=
  required.val.isEmpty || (tokens granted.val).contains required.val

end TeloxideAuth.Scopes
