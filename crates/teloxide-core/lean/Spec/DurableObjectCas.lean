import Spec.AxiomAudit

namespace Teloxide.DurableObjectCas

/-!
The admission model takes the results of the adapter's actual handle, scope
and entry-key comparisons. It does not model Rust pointers or JS lifetimes.

The row model describes the SQL contract independently. Its assumptions are a
unique (scope, entry_key) row, lossless signed i64 binding as decimal text,
an atomic conditional UPDATE within one object, and an error (without a write)
on INTEGER exhaustion in the STRICT table. No out-of-band writes, table drops,
or point-in-time restores are modeled. These assumptions are exercised by
workerd conformance and are not proved by the Rust admission refinement.

The production SQL strings in `crates/teloxide-storage/src/cloudflare_sqlite_v2.rs`
(the `CREATE`/`READ`/`PUT`/`REMOVE`/`INSERT_IF_ABSENT`/`REPLACE_IF_VERSION`
statements and their bindings) are likewise NOT extracted or proved here; this
specification models the SQL contract, not those strings. The `.exhausted`
outcome of `conditionalWrite` also has no production counterpart in that
adapter: on INTEGER overflow the statement fails and production surfaces
`StorageError::Backend` instead of returning an exhausted result.
-/

def eligible (handle scope key : Bool) (revision : Int) : Prop :=
  handle = true ∧ scope = true ∧ key = true ∧ 0 < revision

def admit (handle scope key : Bool) (revision : Int) : Option Int :=
  if handle && scope && key && decide (0 < revision) then some revision else none

@[utf16_audit]
theorem admit_preserves_exact_revision
    (handle scope key : Bool) (revision admitted : Int)
    (h : admit handle scope key revision = some admitted) : admitted = revision := by
  unfold admit at h
  split at h
  · exact (Option.some.inj h).symm
  · contradiction

@[utf16_audit]
theorem admit_rejects_foreign_or_nonpositive
    (handle scope key : Bool) (revision : Int) :
    admit handle scope key revision = none ↔ ¬eligible handle scope key revision := by
  cases handle <;> cases scope <;> cases key <;>
    simp [admit, eligible]

def maxRevision : Int := 9223372036854775807

structure Row where
  live : Bool
  revision : Int

inductive WriteResult where
  | changed
  | exhausted
  | applied (row : Row)

def conditionalWrite (row : Option Row) (expected : Int) (liveAfter : Bool) : WriteResult :=
  match row with
  | none => .changed
  | some current =>
    if current.live && decide (current.revision = expected) then
      if current.revision < maxRevision then .applied ⟨liveAfter, current.revision + 1⟩
      else .exhausted
    else .changed

@[utf16_audit]
theorem conditional_write_applied_iff (row : Row) (expected : Int) (liveAfter : Bool) :
    conditionalWrite (some row) expected liveAfter =
      .applied ⟨liveAfter, row.revision + 1⟩ ↔
      row.live = true ∧ row.revision = expected ∧ row.revision < maxRevision := by
  unfold conditionalWrite
  by_cases live : row.live = true <;>
    by_cases exactRevision : row.revision = expected <;>
    by_cases room : row.revision < maxRevision <;>
    simp_all

@[utf16_audit]
theorem conditional_write_rejects_missing_tombstone_and_stale
    (revision expected : Int) (liveAfter : Bool) (ne : revision ≠ expected) :
    conditionalWrite none expected liveAfter = .changed ∧
    conditionalWrite (some ⟨false, revision⟩) expected liveAfter = .changed ∧
    conditionalWrite (some ⟨true, revision⟩) expected liveAfter = .changed := by
  simp [conditionalWrite, ne]

@[utf16_audit]
theorem conditional_write_exhausted_does_not_wrap (liveAfter : Bool) :
    conditionalWrite (some ⟨true, maxRevision⟩) maxRevision liveAfter = .exhausted := by
  simp [conditionalWrite]

@[utf16_audit]
theorem delete_recreate_does_not_revalidate (revision expected : Int)
    (observed : expected = revision) :
    conditionalWrite (some ⟨true, revision + 2⟩) expected true = .changed := by
  subst expected
  have ne : revision + 2 ≠ revision := by omega
  simp [conditionalWrite, ne]

end Teloxide.DurableObjectCas
