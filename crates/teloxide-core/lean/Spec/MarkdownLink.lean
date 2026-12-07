import Aeneas
import Spec.AxiomAudit

namespace Teloxide.MarkdownLink

open Aeneas Aeneas.Std

/-- Bot API requires escaping ')' and '\\' in link destinations.
Backticks are also escaped to preserve the public helper's output convention. -/
def linkUrlEscape (byte : U8) : Bool :=
  ([41#u8, 92#u8, 96#u8] : List U8).contains byte

end Teloxide.MarkdownLink
