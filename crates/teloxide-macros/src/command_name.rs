/// Selects the name used when registering commands with Telegram.
///
/// Parser prefixes are a local convention for incoming updates and help
/// output; Telegram always registers slash commands. The renamed command name
/// is therefore sent verbatim, without the prefix.
pub(crate) fn registration_name(_prefix: &str, name: String) -> String {
    name
}
