use crate::{
    command::Command, command_enum::CommandEnum, command_name::registration_name, compile_error,
    fields_parse::impl_parse_args, unzip::Unzip, Result,
};

use std::collections::hash_map::Entry;

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::{ext::IdentExt, DeriveInput};

pub(crate) fn bot_commands_impl(input: DeriveInput) -> Result<TokenStream> {
    let data_enum = get_enum_data(&input)?;
    let command_enum = CommandEnum::from_attributes(&input.attrs)?;

    let Unzip(var_init, var_info) = data_enum
        .variants
        .iter()
        .map(|variant| {
            let name = variant.ident.unraw().to_string();
            let command = Command::new(&name, variant.ident.span(), &variant.attrs, &command_enum)?;

            let variant_name = &variant.ident;
            let self_variant = quote! { Self::#variant_name };

            let parse = impl_parse_args(&variant.fields, self_variant, &command.parser);

            Ok((parse, command))
        })
        .collect::<Result<Unzip<Vec<_>, Vec<_>>>>()?;

    validate_command_uniqueness(&var_info)?;

    let type_name = &input.ident;
    let fn_descriptions = impl_descriptions(&var_info, &command_enum);
    let fn_parse = impl_parse(&var_info, &var_init, &command_enum.command_separator);
    let fn_commands = impl_commands(&var_info);

    let trait_impl = quote! {
        impl teloxide::utils::command::BotCommands for #type_name {
            #fn_descriptions
            #fn_parse
            #fn_commands
        }
    };

    Ok(trait_impl)
}

/// Rejects primary commands and aliases that would resolve to the same
/// prefixed wire name.
///
/// Names are matched exactly, after per-variant `rename`/`rename_rule` and
/// prefix application. Different effective names, including the same name
/// under different prefixes, remain allowed. Within one variant an alias equal
/// to its own primary command (or a repeated alias) is ignored: it was already
/// unreachable behind the canonical match arm. Hidden commands and hidden
/// aliases still participate because they are parsed.
fn validate_command_uniqueness(infos: &[Command]) -> Result<()> {
    #[derive(Clone, Copy)]
    enum Definition {
        Primary,
        Alias,
    }

    let mut definitions = std::collections::HashMap::<String, Definition>::new();

    for command in infos {
        let primary = command.get_prefixed_command();
        match definitions.entry(primary.clone()) {
            Entry::Occupied(entry) => {
                let message = match entry.get() {
                    Definition::Primary => {
                        format!("command `{primary}` is defined more than once")
                    }
                    Definition::Alias => {
                        format!("command `{primary}` conflicts with an existing alias")
                    }
                };
                return Err(crate::error::compile_error_at(&message, command.name_span));
            }
            Entry::Vacant(entry) => {
                entry.insert(Definition::Primary);
            }
        }

        for alias in command.get_prefixed_aliases().unwrap_or_default() {
            if alias == primary {
                continue;
            }
            match definitions.entry(alias.clone()) {
                Entry::Occupied(entry) => {
                    let message = match entry.get() {
                        Definition::Primary => {
                            format!("alias `{alias}` conflicts with an existing command")
                        }
                        Definition::Alias => format!("alias `{alias}` is defined more than once"),
                    };
                    return Err(crate::error::compile_error_at(&message, command.aliases_span()));
                }
                Entry::Vacant(entry) => {
                    entry.insert(Definition::Alias);
                }
            }
        }
    }

    Ok(())
}

fn impl_commands(infos: &[Command]) -> proc_macro2::TokenStream {
    let commands = infos.iter().filter(|command| command.description_is_enabled()).map(|command| {
        let name = registration_name(&command.prefix, command.name.clone());
        let description = command.description().unwrap_or_default();
        quote! { BotCommand::new(#name, #description) }
    });

    quote! {
        fn bot_commands() -> ::std::vec::Vec<teloxide::types::BotCommand> {
            use teloxide::types::BotCommand;
            ::std::vec![#(#commands),*]
        }
    }
}

fn impl_descriptions(infos: &[Command], global: &CommandEnum) -> proc_macro2::TokenStream {
    let command_descriptions = infos
        .iter()
        .filter(|command| command.description_is_enabled())
        .map(|command @ Command { prefix, name, aliases, ..}| {
            let description = command.description().unwrap_or_default();
            let aliases = if !command.hidden_aliases { aliases.clone().map(|(aliases, _)| aliases).unwrap_or_default() } else { Default::default() };
            quote! { CommandDescription { prefix: #prefix, command: #name, description: #description, aliases: &[#(#aliases),*]} }
        });

    let warnings = infos.iter().filter_map(|command| command.deprecated_description_off_span()).map(|span| {
        quote_spanned! {  span =>
            const _: () = {
                #[deprecated(note="\n`description = \"off\"` is deprecated, use `hide` instead")]
                struct Deprecated;
                _ = Deprecated;
            };
        }
    });

    let global_description = match global.description.as_ref().map(|(d, _)| d) {
        Some(gd) => quote! { .global_description(#gd) },
        None => quote! {},
    };

    quote! {
        fn descriptions() -> teloxide::utils::command::CommandDescriptions<'static> {
            use teloxide::utils::command::{CommandDescriptions, CommandDescription};
            use std::borrow::Cow;

            #(#warnings)*

            CommandDescriptions::new(&[
                #(#command_descriptions),*
            ])
            #global_description
        }
    }
}

fn impl_parse(
    infos: &[Command],
    variants_initialization: &[proc_macro2::TokenStream],
    command_separator: &str,
) -> proc_macro2::TokenStream {
    let matching_values = infos.iter().map(|c| c.get_prefixed_command());
    let aliases = infos.iter().map(|c| c.get_prefixed_aliases().unwrap_or_default());

    quote! {
         fn parse(s: &str, bot_name: &str) -> ::std::result::Result<Self, teloxide::utils::command::ParseError> {
              // FIXME: we should probably just call a helper function from `teloxide`, instead of parsing command syntax ourselves
              use std::str::FromStr;
              use teloxide::utils::command::ParseError;

              // 2 is used to only split once (=> in two parts),
              // we only need to split the command and the rest of arguments.
              let mut words = s.splitn(2, #command_separator);

              // Unwrap: split iterators always have at least one item
              let header = words.next().unwrap();
              let command = match header.split_once('@') {
                  ::std::option::Option::None => header,
                  ::std::option::Option::Some((command, username))
                      if !username.is_empty() && !username.contains('@')
                          && username.eq_ignore_ascii_case(bot_name) => command,
                  ::std::option::Option::Some((_, username)) =>
                      return ::std::result::Result::Err(ParseError::WrongBotName(username.to_owned())),
              };

              let args = words.next().unwrap_or("").to_owned();
              match command {
                   #(
                        #matching_values => Ok(#variants_initialization),
                   )*
                   #(
                        c if [#(#aliases),*].contains(&c) => Ok(#variants_initialization),
                   )*
                   _ => ::std::result::Result::Err(ParseError::UnknownCommand(command.to_owned())),
              }
         }
    }
}

fn get_enum_data(input: &DeriveInput) -> Result<&syn::DataEnum> {
    match &input.data {
        syn::Data::Enum(data) => Ok(data),
        _ => Err(compile_error("`BotCommands` is only allowed for enums")),
    }
}
