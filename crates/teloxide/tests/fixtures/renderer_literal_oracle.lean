/- Regenerate the fixture from the repository root with the pinned Lean:
   root=$PWD
   (cd crates/teloxide-core/lean
    lake build Spec.RendererLiteral >&2
    lake env lean --run "$root/crates/teloxide/tests/fixtures/renderer_literal_oracle.lean") \
     > crates/teloxide/tests/fixtures/renderer_literal_ascii.tsv
-/
import Spec.RendererLiteral

open Teloxide.RendererLiteral

def main : IO Unit := do
  for i in [0:128] do
    let c := Char.ofNat i
    let format (cs : List Char) := String.intercalate "," (cs.map (fun x => toString x.toNat))
    IO.println s!"{i}\t{format (htmlChar c)}\t{format (markdownChar c)}"
