import Spec.AxiomAudit

/- A model of literal-text escaping, not of all Telegram HTML or MarkdownV2.
The input to each decoder is a stream of Unicode scalars. -/
namespace Teloxide.RendererLiteral

def markdownReserved (c : Char) : Bool :=
  match c with
  | '\\' | '_' | '*' | '[' | ']' | '(' | ')' | '~' | '`' | '>' | '#' | '+'
  | '-' | '=' | '|' | '{' | '}' | '.' | '!' => true
  | _ => false

def markdownChar (c : Char) : List Char :=
  if markdownReserved c then ['\\', c] else [c]

def markdownDecode : List Char → List Char
  | '\\' :: c :: rest => c :: markdownDecode rest
  | c :: rest => c :: markdownDecode rest
  | [] => []

@[utf16_audit]
private theorem backslashReserved : markdownReserved '\\' = true := by decide

@[utf16_audit]
private theorem markdownStep (c : Char) (tail : List Char) :
    markdownDecode (markdownChar c ++ tail) = c :: markdownDecode tail := by
  by_cases h : c = '\\'
  · subst c
    simp [markdownChar, backslashReserved, markdownDecode]
  · cases hr : markdownReserved c
    · simp [markdownChar, hr]
      cases tail with
      | nil => simp [markdownDecode]
      | cons head tail => simp [markdownDecode, h]
    · simp [markdownChar, hr, markdownDecode]

@[utf16_audit]
theorem markdown_roundtrip (text : List Char) :
    markdownDecode (text.flatMap markdownChar) = text := by
  induction text with
  | nil => rfl
  | cons c rest ih => simpa [List.flatMap_cons, markdownStep] using congrArg (c :: ·) ih

def htmlChar (c : Char) : List Char :=
  if c = '&' then "&amp;".toList
  else if c = '<' then "&lt;".toList
  else if c = '>' then "&gt;".toList
  else [c]

def htmlDecode : List Char → List Char
  | '&' :: 'a' :: 'm' :: 'p' :: ';' :: rest => '&' :: htmlDecode rest
  | '&' :: 'l' :: 't' :: ';' :: rest => '<' :: htmlDecode rest
  | '&' :: 'g' :: 't' :: ';' :: rest => '>' :: htmlDecode rest
  | c :: rest => c :: htmlDecode rest
  | [] => []

@[utf16_audit]
private theorem htmlStep (c : Char) (tail : List Char) :
    htmlDecode (htmlChar c ++ tail) = c :: htmlDecode tail := by
  by_cases ha : c = '&'
  · subst c
    simp [htmlChar, htmlDecode]
  · by_cases hl : c = '<'
    · subst c
      simp [htmlChar, htmlDecode]
    · by_cases hg : c = '>'
      · subst c
        simp [htmlChar, htmlDecode]
      · simp [htmlChar, ha, hl, hg, htmlDecode]

@[utf16_audit]
theorem html_roundtrip (text : List Char) :
    htmlDecode (text.flatMap htmlChar) = text := by
  induction text with
  | nil => rfl
  | cons c rest ih => simpa [List.flatMap_cons, htmlStep] using congrArg (c :: ·) ih

@[utf16_audit]
theorem markdown_non_ascii (c : Char) (h : 128 ≤ c.toNat) :
    markdownChar c = [c] := by
  unfold markdownChar markdownReserved
  split
  all_goals first
    | rfl
    | exfalso; revert h; decide

@[utf16_audit]
theorem html_non_ascii (c : Char) (h : 128 ≤ c.toNat) :
    htmlChar c = [c] := by
  unfold htmlChar
  split
  · subst c; exfalso; revert h; decide
  · split
    · subst c; exfalso; revert h; decide
    · split
      · subst c; exfalso; revert h; decide
      · rfl

end Teloxide.RendererLiteral
