import Lean
import Spec.Utf16

open Lean Teloxide.Utf16

private def requiredField (json : Json) (name : String) : Except String Json :=
  json.getObjVal? name

private def requiredNat (json : Json) (name : String) : Except String Nat := do
  let value ← requiredField json name
  value.getNat?

private def parseNatArray (json : Json) : Except String (Array Nat) := do
  let values ← json.getArr?
  values.mapM Json.getNat?

private def parseEntity (json : Json) : Except String (Entity Json) := do
  let kind ← requiredField json "kind"
  let offset ← requiredNat json "offset"
  let length ← requiredNat json "length"
  pure { kind, offset, length }

private def parseEntities (json : Json) : Except String (Array (Entity Json)) := do
  let values ← json.getArr?
  values.mapM parseEntity

private def rangeErrorName : RangeError → String
  | .empty => "empty"
  | .overflow => "overflow"
  | .invalidBoundary => "invalid_boundary"

private def parsedEntityJson (entity : ParsedEntity Json) : Json :=
  Json.mkObj
    [ ("kind", entity.kind)
    , ("start", toJson entity.range.1)
    , ("end", toJson entity.range.2)
    ]

private def processRequest (request : Json) : Except String Json := do
  let textJson ← requiredField request "text"
  let text ← textJson.getStr?
  let max ← requiredNat request "max"
  let offsetsJson ← requiredField request "offsets"
  let offsets ← parseNatArray offsetsJson
  let entitiesJson ← requiredField request "entities"
  let entities ← parseEntities entitiesJson
  let boundaries := Boundaries text.toList
  let mappedOffsets := offsets.map fun offset =>
    match Lookup boundaries offset with
    | some byte => toJson byte
    | none => Json.null
  let lossy := parseLossy boundaries max entities.toList
  let checked := match parseChecked boundaries max entities.toList with
    | .ok parsed =>
        Json.mkObj [("ok", Json.arr (parsed.toArray.map parsedEntityJson))]
    | .error (index, reason) =>
        Json.mkObj
          [ ("error", Json.mkObj
              [ ("index", toJson index)
              , ("reason", toJson (rangeErrorName reason))
              ])
          ]
  pure <| Json.mkObj
    [ ("offsets", Json.arr mappedOffsets)
    , ("lossy", Json.arr (lossy.toArray.map parsedEntityJson))
    , ("checked", checked)
    ]

def main : IO Unit := do
  let stdin ← IO.getStdin
  let stdout ← IO.getStdout
  let input ← stdin.readToEnd
  for line in input.splitOn "\n" do
    if !line.isEmpty then
      match Json.parse line >>= processRequest with
      | .ok result => stdout.putStrLn result.compress
      | .error message => throw <| IO.userError message
