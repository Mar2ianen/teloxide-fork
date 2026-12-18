import Std
import Spec.AxiomAudit

/-! Policy over previously recognized legacy results and viable literal
candidates. Route IDs and argument/error payloads are abstract; no string,
token, encoding, parser, or effect claims are made here. -/
namespace Teloxide.CommandRoute

inductive Decision (α : Type) where
  | unknown
  | unique (value : α)
  | ambiguous
  | legacy (value : α)
  | legacyError (error : α)

def select (legacy : Option (Except α α)) (candidates : List α) : Decision α :=
  match legacy with
  | some (.ok value) => .legacy value
  | some (.error err) => .legacyError err
  | none =>
    match candidates with
    | [] => .unknown
    | [candidate] => .unique candidate
    | _ :: _ :: _ => .ambiguous

def advance (state : Decision α) (hit : Option α) : Decision α :=
  match state with
  | .unknown => select none hit.toList
  | .unique previous => select none (previous :: hit.toList)
  | .ambiguous => .ambiguous
  | .legacy value => select (some (.ok value)) hit.toList
  | .legacyError err => select (some (.error err)) hit.toList

@[utf16_audit]
theorem legacy_preserves_route_and_arguments (route args : Nat) (candidates : List (Nat × Nat)) :
    select (some (.ok (route, args))) candidates = .legacy (route, args) := rfl

@[utf16_audit]
theorem legacy_error_never_falls_back (err : α) (candidates : List α) :
    select (some (.error err)) candidates = .legacyError err := rfl

@[utf16_audit]
theorem unique_iff_one_viable (xs : List α) (value : α) :
    select none xs = .unique value ↔ xs = [value] := by
  cases xs with
  | nil => simp [select]
  | cons x tail => cases tail <;> simp [select]

@[utf16_audit]
theorem ambiguous_iff_at_least_two (xs : List α) :
    select none xs = .ambiguous ↔ 2 ≤ xs.length := by
  cases xs with
  | nil => simp [select]
  | cons x tail =>
    cases tail with
    | nil => simp [select]
    | cons y rest => simp [select] <;> omega

@[utf16_audit]
theorem ambiguity_ignores_declaration_order (xs ys : List α) (same : xs.Perm ys) :
    select none xs = .ambiguous ↔ select none ys = .ambiguous := by
  rw [ambiguous_iff_at_least_two, ambiguous_iff_at_least_two, same.length_eq]

@[utf16_audit]
theorem advance_select (legacy : Option (Except α α)) (xs : List α) (hit : Option α) :
    advance (select legacy xs) hit = select legacy (xs ++ hit.toList) := by
  cases legacy with
  | some outcome => cases outcome <;> rfl
  | none =>
    cases xs with
    | nil => rfl
    | cons x tail => cases tail <;> rfl

@[utf16_audit]
theorem fold_refines_selection (legacy : Option (Except α α)) (xs : List α)
    (events : List (Option α)) :
    events.foldl advance (select legacy xs) = select legacy (xs ++ events.filterMap id) := by
  induction events generalizing xs with
  | nil => simp
  | cons head tail ih =>
    rw [List.foldl_cons, advance_select, ih, List.append_assoc]
    cases head <;> rfl

end Teloxide.CommandRoute
