pub(crate) const fn positive_link_id(id: i32) -> bool {
    id > 0
}

pub(crate) const fn ordinary_link_markers(has_ephemeral_id: bool, has_receiver: bool) -> bool {
    !has_ephemeral_id && !has_receiver
}
