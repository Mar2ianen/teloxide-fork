import Lean
import Spec.Scopes

open Lean Aeneas Aeneas.Std TeloxideAuth.Scopes

/-- Byte value of a JSON number. Values above 255 are rejected: the
oracle fails closed instead of silently reducing. -/
private def byteOfNat (n : Nat) : Except String Std.U8 :=
  if h : n < 256 then .ok (Std.U8.ofNatCore n h) else .error "byte value above 255"

/-- The byte list as an Aeneas slice. Inputs longer than `Usize.max`
cannot be represented and are rejected rather than truncated. -/
private def sliceOfBytes (l : List Nat) : Except String (Slice Std.U8) := do
  let bs ← l.mapM byteOfNat
  if h : bs.length ≤ Std.Usize.max then .ok (Slice.from bs h)
  else .error "byte list above Usize.max"

private def processRequest (request : Json) : Except String Json := do
  let bytesJson ← request.getObjVal? "bytes"
  let arr ← bytesJson.getArr?
  let nums ← arr.mapM Json.getNat?
  let slice ← sliceOfBytes nums.toList
  pure <| Json.mkObj [("valid", toJson (scopeValid slice))]

def main : IO Unit := do
  let stdin ← IO.getStdin
  let stdout ← IO.getStdout
  let input ← stdin.readToEnd
  for line in input.splitOn "\n" do
    if !line.isEmpty then
      match Json.parse line >>= processRequest with
      | .ok result => stdout.putStrLn result.compress
      | .error message => throw <| IO.userError message
