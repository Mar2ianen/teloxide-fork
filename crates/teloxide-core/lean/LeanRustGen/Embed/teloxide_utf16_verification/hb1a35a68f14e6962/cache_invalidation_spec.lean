import Spec.CacheInvalidation
namespace cache_invalidation_spec

open Aeneas Aeneas.Std

def valid_disposition (disposition : Std.U8) : Prop :=
  Teloxide.CacheInvalidation.validDisposition disposition

def invalidates (disposition : Std.U8) : Bool :=
  Teloxide.CacheInvalidation.invalidates disposition

def drop_disposition (started resolved : Bool) : Std.U8 :=
  Teloxide.CacheInvalidation.dropDisposition started resolved

end cache_invalidation_spec
