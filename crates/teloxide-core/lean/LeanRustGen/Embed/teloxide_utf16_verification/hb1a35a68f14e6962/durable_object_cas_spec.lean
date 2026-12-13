import Aeneas
import Spec.DurableObjectCas
namespace durable_object_cas_spec

open Aeneas Aeneas.Std

def admitted_revision
    (same_handle same_scope same_key : Bool) (revision : I64) : Option I64 :=
  if (Teloxide.DurableObjectCas.admit same_handle same_scope same_key revision.val).isSome
  then some revision
  else none

end durable_object_cas_spec
