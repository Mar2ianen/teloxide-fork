import Spec.MarkdownLink
namespace markdown_link_spec

open Aeneas Aeneas.Std

def link_url_escape (byte : Std.U8) : Bool :=
  Teloxide.MarkdownLink.linkUrlEscape byte

end markdown_link_spec
