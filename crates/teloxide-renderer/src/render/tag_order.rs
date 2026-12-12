use std::cmp::Ordering;

/// At a shared edge, larger opposite coordinates render first. Source index
/// only determines nesting between identical spans.
pub(crate) fn shared_edge_order(
    left_extent: usize,
    right_extent: usize,
    left_index: usize,
    right_index: usize,
    closing: bool,
) -> Ordering {
    if left_extent > right_extent {
        return Ordering::Less;
    }
    if left_extent < right_extent {
        return Ordering::Greater;
    }

    let (left, right) = if closing { (right_index, left_index) } else { (left_index, right_index) };
    if left < right {
        Ordering::Less
    } else if left > right {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}
