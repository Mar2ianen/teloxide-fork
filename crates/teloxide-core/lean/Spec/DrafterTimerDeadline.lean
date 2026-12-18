namespace Teloxide.DrafterTimerDeadline

/-- An operation can arm its own timer only with checked evidence. Its
    exact identity is preserved. An already enclosed request can instead
    use its enclosing timer. Values are opaque; this is not a clock model. -/
def choose {α : Type} : Option α → Bool → α → Option α × α
  | some deadline, true, _ => (some deadline, deadline)
  | _, _, enclosing => (none, enclosing)

end Teloxide.DrafterTimerDeadline
