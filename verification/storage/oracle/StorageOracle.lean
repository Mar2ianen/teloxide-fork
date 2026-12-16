import Lean
import ScopeSpec

open Lean

private def process (request : Json) : Except String Json := do
  let bytesJson ← request.getObjVal? "bytes"
  let bytes ← bytesJson.getArr?
  let numbers ← bytes.mapM Json.getNat?
  if numbers.any (· > 255) then
    throw "byte value above 255"
  pure <| Json.mkObj [("valid", toJson (StorageScope.valid numbers.toList))]

def main : IO Unit := do
  let stdin ← IO.getStdin
  let stdout ← IO.getStdout
  let input ← stdin.readToEnd
  for line in input.splitOn "\n" do
    if !line.isEmpty then
      match Json.parse line >>= process with
      | .ok verdict => stdout.putStrLn verdict.compress
      | .error message => throw <| IO.userError message
