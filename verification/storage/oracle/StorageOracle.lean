import Lean
import Spec.Scopes

open Lean Aeneas Aeneas.Std TeloxideAuth.Scopes

/-- Byte value of a JSON number, reduced modulo 256. The differential
generator only emits values in `0..=255`; the reduction keeps this
oracle total on any input. -/
private def byteOfNat (n : Nat) : Std.U8 :=
  Std.U8.ofNatCore (n % 256) (by exact Nat.mod_lt n (by decide))

/-- The byte list as an Aeneas slice. Inputs longer than `Usize.max`
cannot be represented and fall back to the empty slice; the
differential generator stays far below that bound. -/
private def sliceOfBytes (l : List Nat) : Slice Std.U8 :=
  let bs := l.map byteOfNat
  if h : bs.length ≤ Std.Usize.max then Slice.from bs h else Slice.new Std.U8

private def processRequest (request : Json) : Except String Json := do
  let bytesJson ← request.getObjVal? "bytes"
  let arr ← bytesJson.getArr?
  let nums ← arr.mapM Json.getNat?
  pure <| Json.mkObj [("valid", toJson (scopeValid (sliceOfBytes nums.toList)))]

def main : IO Unit := do
  let stdin ← IO.getStdin
  let stdout ← IO.getStdout
  let input ← stdin.readToEnd
  for line in input.splitOn "\n" do
    if !line.isEmpty then
      match Json.parse line >>= processRequest with
      | .ok result => stdout.putStrLn result.compress
      | .error message => throw <| IO.userError message
