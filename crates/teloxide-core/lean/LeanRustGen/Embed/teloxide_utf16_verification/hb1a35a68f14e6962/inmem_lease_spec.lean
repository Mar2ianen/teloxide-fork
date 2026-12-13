import Aeneas
namespace inmem_lease_spec

-- Admission matrix: only a bare Wasm target lacks the std clock.
def admits : Bool → Bool → Bool
  | true, true => false
  | _, _ => true

end inmem_lease_spec
