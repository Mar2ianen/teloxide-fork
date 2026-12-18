namespace Teloxide.OutboxHeartbeat

/-- Only an existing candidate that survives runtime timer rounding is
    admissible. Preserve its identity, never substitute a shorter deadline.
    The instant and rounding checks are external platform operations. -/
def admit {α : Type} : Option α → Bool → Option α
  | some deadline, true => some deadline
  | _, _ => none

end Teloxide.OutboxHeartbeat
