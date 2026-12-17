import Lean
import ScopeSpec

open Lean

private def process (request : Json) : Except String Json := do
  let valid ← if (request.getObjVal? "codepoints").isOk then do
    let encoded ← request.getObjVal? "codepoints"
    let numbers ← (← encoded.getArr?).mapM Json.getNat?
    if numbers.any (fun n => (n > 0x10ffff) || ((0xd800 ≤ n) && (n ≤ 0xdfff))) then
      throw "not a Unicode scalar value"
    pure (StorageKey.valid numbers.toList)
  else do
    let encoded ← request.getObjVal? "bytes"
    let numbers ← (← encoded.getArr?).mapM Json.getNat?
    if numbers.any (· > 255) then
      throw "byte value above 255"
    pure (StorageScope.valid numbers.toList)
  pure <| Json.mkObj [("valid", toJson valid)]

def main : IO Unit := do
  let stdin ← IO.getStdin
  let stdout ← IO.getStdout
  let input ← stdin.readToEnd
  for line in input.splitOn "\n" do
    if !line.isEmpty then
      match Json.parse line >>= process with
      | .ok verdict => stdout.putStrLn verdict.compress
      | .error message => throw <| IO.userError message
