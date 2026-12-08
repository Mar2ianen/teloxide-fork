/// Chooses the username used for command help.
///
/// A username from `get_me` replaces any previously configured one. When
/// Telegram omits it, `None` clears the previous suffix.
pub(crate) fn replace_help_username(
    _previous: Option<String>,
    from_me: Option<String>,
) -> Option<String> {
    from_me
}
