/- Regenerate the fixture from the repository root with the pinned Lean:
   dir=$(mktemp -d)
   lean -o "$dir/RendererLiteral.olean" crates/teloxide-core/lean/Spec/RendererLiteral.lean
   LEAN_PATH="$dir" lean --run crates/teloxide/tests/fixtures/renderer_literal_oracle.lean \
     > crates/teloxide/tests/fixtures/renderer_literal_ascii.tsv
-/
import RendererLiteral

open Teloxide.RendererLiteral

def main : IO Unit := do
  for i in [0:128] do
    let c := Char.ofNat i
    let format (cs : List Char) := String.intercalate "," (cs.map (fun x => toString x.toNat))
    IO.println s!"{i}\t{format (htmlChar c)}\t{format (markdownChar c)}"
