import Aeneas
namespace server_failure_spec

open Aeneas Aeneas.Std

-- The status class is the hundreds digit, and HTTP has precedence.
def authoritativeStatus (http envelope : U16) : U16 :=
  if http.val / 100 = 5 then http
  else if envelope.val / 100 = 5 then envelope
  else 0#u16

end server_failure_spec
