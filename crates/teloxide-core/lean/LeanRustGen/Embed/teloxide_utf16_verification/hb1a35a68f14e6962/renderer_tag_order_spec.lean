import Spec.RendererTagOrder
namespace renderer_tag_order_spec

open Aeneas Aeneas.Std

def shared_edge_precedes (left_extent right_extent left_index right_index : Usize)
    (closing : Bool) : Bool :=
  Teloxide.RendererTagOrder.sharedEdgePrecedes left_extent right_extent left_index right_index closing

end renderer_tag_order_spec
