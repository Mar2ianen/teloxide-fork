import Spec.Scopes
namespace scope_spec

open Aeneas Aeneas.Std

def scope_valid (s : Slice U8) : Bool :=
  TeloxideAuth.Scopes.scopeValid s

def scoped_key_valid (s : Slice U8) : Bool :=
  TeloxideAuth.Scopes.scopedKeyValid s

end scope_spec
