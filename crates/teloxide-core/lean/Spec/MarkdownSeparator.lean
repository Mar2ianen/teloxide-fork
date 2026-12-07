import Aeneas

namespace Teloxide.MarkdownSeparator

open Aeneas Aeneas.Std

/-- An italic opener needs separation from a leading underline marker. -/
def italicNeedsSeparator (input : List U8) : Bool :=
  match input with
  | a :: b :: _ => (a == 95#u8) && (b == 95#u8)
  | _ => false

/-- A terminal underscore is escaped iff its immediately preceding run of
backslashes has odd length. This specifies delimiter choice, not parsing. -/
def underlineNeedsSeparator (input : List U8) : Bool :=
  match input.reverse with
  | last :: before => (last == 95#u8) &&
      ((before.takeWhile (· == 92#u8)).length % 2 == 0)
  | [] => false

end Teloxide.MarkdownSeparator
