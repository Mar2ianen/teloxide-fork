const fn inherit(explicit: Option<bool>, parent: bool) -> bool {
    match explicit {
        Some(value) => value,
        None => parent,
    }
}

pub(crate) const fn inherit_permissions(
    pin: bool,
    send: bool,
    topics: Option<bool>,
    reactions: Option<bool>,
    edit_tag: Option<bool>,
) -> (bool, bool, bool) {
    (inherit(topics, pin), inherit(reactions, send), inherit(edit_tag, pin))
}
