import Spec.Scopes
namespace scope_spec

open Aeneas Aeneas.Std

def scope_valid (s : Str) : Bool :=
  TeloxideAuth.Scopes.scopeValid s

def scoped_key_valid (s : Str) : Bool :=
  TeloxideAuth.Scopes.scopedKeyValid s

end scope_spec
