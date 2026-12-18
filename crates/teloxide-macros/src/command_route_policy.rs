// This exact item is emitted into the derived command's local selection
// block and extracted by the verifier. Tokenization and dispatch are external
// to this policy: their boundary passes a matched route and its argument
// payload unchanged.
pub enum CommandRoute<T> {
    Unknown,
    Unique(T),
    Ambiguous,
    Legacy(T),
    LegacyError(T),
}

pub fn command_route_step<T>(
    state: CommandRoute<T>,
    matched: ::core::option::Option<T>,
) -> CommandRoute<T> {
    match (state, matched) {
        (CommandRoute::Unknown, ::core::option::Option::Some(route)) => CommandRoute::Unique(route),
        (CommandRoute::Unique(_), ::core::option::Option::Some(_)) => CommandRoute::Ambiguous,
        (state, _) => state,
    }
}
