extern crate proc_macro;

mod attr;
mod bot_commands;
mod command;
mod command_attr;
mod command_enum;
mod command_name;
mod error;
mod fields_parse;
mod rename_rules;
mod unzip;

pub(crate) use error::{compile_error, Result};
use syn::{parse_macro_input, DeriveInput};

use crate::bot_commands::bot_commands_impl;
use proc_macro::TokenStream;

/// Suffix making generated local bindings unique to one expansion,
/// derived from the derive input's span position. Proc-macro local
/// bindings are not hygienic (mixed-site locals still resolve against
/// call-site const generic parameters, which Rust forbids shadowing),
/// so generated locals carry this suffix: `s` becomes e.g.
/// `s__teloxide_hygiene_12_4`, which cannot collide with a caller
/// const parameter in practice while staying deterministic per input.
pub(crate) fn hygiene_suffix(span: proc_macro2::Span) -> String {
    let start = span.start();
    format!("{}_{}", start.line, start.column)
}

/// A generated local binding identifier with the expansion-unique
/// hygiene suffix attached.
pub(crate) fn local_ident(name: &str, hygiene_suffix: &str) -> syn::Ident {
    syn::Ident::new(
        &format!("{name}__teloxide_hygiene_{hygiene_suffix}"),
        proc_macro2::Span::call_site(),
    )
}

#[proc_macro_derive(BotCommands, attributes(command))]
pub fn bot_commands_derive(tokens: TokenStream) -> TokenStream {
    let input = parse_macro_input!(tokens as DeriveInput);

    bot_commands_impl(input).unwrap_or_else(<_>::into).into()
}
