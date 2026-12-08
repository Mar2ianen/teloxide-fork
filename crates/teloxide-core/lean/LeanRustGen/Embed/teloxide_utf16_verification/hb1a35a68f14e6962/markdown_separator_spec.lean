import Spec.MarkdownSeparator
namespace markdown_separator_spec

open Aeneas Aeneas.Std

def italic_needs_separator (input : Slice U8) : Bool :=
  Teloxide.MarkdownSeparator.italicNeedsSeparator input.val

def underline_needs_separator (input : Slice U8) : Bool :=
  Teloxide.MarkdownSeparator.underlineNeedsSeparator input.val

end markdown_separator_spec
