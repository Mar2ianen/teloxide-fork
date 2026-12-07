/// Explicit entities, even an empty array, and explicit modes both win over an
/// adaptor default.
#[inline]
pub(crate) fn should_apply_default(has_entities: bool, has_mode: bool) -> bool {
    !has_entities && !has_mode
}
