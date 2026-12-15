import Aeneas
import Spec.DrafterPreviewAddress
namespace drafter_preview_address_spec

open Aeneas Aeneas.Std

def routeCode (business modern receiver callback : Bool) : U8 :=
  match Teloxide.DrafterPreviewAddress.route business [modern, receiver, callback] with
  | .ordinary => 0#u8
  | .business => 1#u8
  | .ephemeral => 2#u8

end drafter_preview_address_spec
