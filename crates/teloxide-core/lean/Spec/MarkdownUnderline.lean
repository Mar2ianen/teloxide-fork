import Aeneas

/-!
Byte-level contract for a trailing MarkdownV2 italic delimiter before an
underline closer. This only decides whether a separator is needed; it
does not specify Markdown rendering or the behavior of Telegram's parser.
-/
namespace Teloxide.MarkdownUnderline

open Aeneas Aeneas.Std

/-- A final underscore needs separation exactly when its maximal preceding
backslash run has even length, including length zero. -/
def needsSeparator (bytes : Slice U8) : Bool :=
  match bytes.val.reverse with
  | [] => false
  | last :: preceding =>
    last == 95#u8 && ((preceding.takeWhile (· == 92#u8)).length % 2 == 0)

end Teloxide.MarkdownUnderline
