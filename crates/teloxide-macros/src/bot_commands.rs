use crate::{
    command::Command,
    command_enum::CommandEnum,
    command_name::registration_name,
    compile_error,
    error::compile_error_at,
    fields_parse::{impl_parse_args, ParserBindings},
    unzip::Unzip,
    Result,
};

use std::collections::{hash_map::Entry, BTreeSet};

use proc_macro2::{Ident, Span, TokenStream, TokenTree};
use quote::{quote, quote_spanned};
use syn::{ext::IdentExt, DeriveInput};

/// Resolve the runtime's actual dependency name, including Cargo aliases.
fn teloxide_crate_path() -> Result<TokenStream> {
    use proc_macro_crate::{crate_name, Error, FoundCrate};

    let (resolved, own_name) = match crate_name("telorite") {
        Err(Error::CrateNotFound { .. }) => (crate_name("teloxide"), quote!(::teloxide)),
        found => (found, quote!(::telorite)),
    };
    match resolved {
        // Examples, doctests and the library all use the canonical path.
        Ok(FoundCrate::Itself) => Ok(own_name),
        Ok(FoundCrate::Name(name)) => {
            let ident = syn::Ident::new(&name, proc_macro2::Span::call_site());
            Ok(quote!(::#ident))
        }
        Err(Error::CrateNotFound { .. }) => Err(compile_error_at(
            concat!(
                "the `BotCommands` derive requires a direct `telorite` dependency (or a direct ",
                "`teloxide` dependency for the original runtime); add it to [dependencies], ",
                "not only through a re-exporting crate"
            ),
            proc_macro2::Span::call_site(),
        )),
        Err(_) => Ok(own_name),
    }
}

// Mixed-site spans handle ordinary local scopes, but a generated binding
// still must not shadow a const parameter. Also reserve identifiers from
// custom parser paths and other caller-supplied tokens.
fn local_names(input: &DeriveInput) -> impl FnMut(&str) -> Ident {
    fn collect(tokens: TokenStream, names: &mut BTreeSet<String>) {
        for token in tokens {
            match token {
                TokenTree::Ident(ident) => {
                    names.insert(ident.unraw().to_string());
                }
                TokenTree::Group(group) => collect(group.stream(), names),
                TokenTree::Punct(_) | TokenTree::Literal(_) => {}
            }
        }
    }

    let mut names = BTreeSet::new();
    collect(quote!(#input), &mut names);
    move |role| {
        let mut name = format!("__teloxide_{role}");
        while !names.insert(name.clone()) {
            name.push('_');
        }
        Ident::new(&name, Span::mixed_site())
    }
}

pub(crate) fn bot_commands_impl(input: DeriveInput) -> Result<TokenStream> {
    let crate_path = teloxide_crate_path()?;
    let data_enum = get_enum_data(&input)?;
    let command_enum = CommandEnum::from_attributes(&input.attrs)?;
    let mut local = local_names(&input);
    let args = local("args");
    let bindings = ParserBindings::new(args.clone(), &mut local);

    let Unzip(var_init, var_info) = data_enum
        .variants
        .iter()
        .map(|variant| {
            let name = variant.ident.unraw().to_string();
            let command = Command::new(&name, variant.ident.span(), &variant.attrs, &command_enum)?;

            // Field-level `#[command(...)]` has no defined meaning
            // and was previously ignored silently (#536).
            for field in variant.fields.iter() {
                for attr in &field.attrs {
                    if attr.path().is_ident("command") {
                        return Err(compile_error_at(
                            "`#[command(...)]` on fields is not supported: it has no effect and \
                             is rejected instead of being silently ignored",
                            syn::spanned::Spanned::span(attr),
                        ));
                    }
                }
            }

            let variant_name = &variant.ident;
            let self_variant = quote! { Self::#variant_name };

            let parse = impl_parse_args(
                &variant.fields,
                self_variant,
                &command.parser,
                &crate_path,
                &bindings,
            );

            Ok((parse, command))
        })
        .collect::<Result<Unzip<Vec<_>, Vec<_>>>>()?;

    validate_command_uniqueness(&var_info)?;

    let type_name = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    let fn_descriptions = impl_descriptions(&var_info, &command_enum, &crate_path);
    let fn_parse = impl_parse(
        &var_info,
        &var_init,
        &command_enum.command_separator,
        &crate_path,
        &args,
        &mut local,
    );
    let fn_commands = impl_commands(&var_info, &crate_path);

    let trait_impl = quote! {
        impl #impl_generics #crate_path::utils::command::BotCommands
            for #type_name #ty_generics #where_clause
        {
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

fn impl_commands(infos: &[Command], crate_path: &TokenStream) -> TokenStream {
    let commands = infos.iter().filter(|command| command.description_is_enabled()).map(|command| {
        let name = registration_name(&command.prefix, command.name.clone());
        let description = command.description().unwrap_or_default();
        quote! { #crate_path::types::BotCommand::new(#name, #description) }
    });

    quote! {
        fn bot_commands() -> ::std::vec::Vec<#crate_path::types::BotCommand> {
            ::std::vec![#(#commands),*]
        }
    }
}

fn impl_descriptions(
    infos: &[Command],
    global: &CommandEnum,
    crate_path: &TokenStream,
) -> TokenStream {
    let command_descriptions = infos
        .iter()
        .filter(|command| command.description_is_enabled())
        .map(|command @ Command { prefix, name, aliases, ..}| {
            let description = command.description().unwrap_or_default();
            let aliases = if !command.hidden_aliases { aliases.clone().map(|(aliases, _)| aliases).unwrap_or_default() } else { Default::default() };
            quote! { #crate_path::utils::command::CommandDescription { prefix: #prefix, command: #name, description: #description, aliases: &[#(#aliases),*]} }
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
        fn descriptions() -> #crate_path::utils::command::CommandDescriptions<'static> {
            #(#warnings)*

            #crate_path::utils::command::CommandDescriptions::new(&[
                #(#command_descriptions),*
            ])
            #global_description
        }
    }
}

fn impl_parse(
    infos: &[Command],
    variants_initialization: &[TokenStream],
    command_separator: &str,
    crate_path: &TokenStream,
    args: &Ident,
    local: &mut impl FnMut(&str) -> Ident,
) -> TokenStream {
    let matching_values = infos.iter().map(|c| c.get_prefixed_command());
    let aliases = infos.iter().map(|c| c.get_prefixed_aliases().unwrap_or_default());
    let text = local("text");
    let bot_name = local("bot_name");
    let words = local("words");
    let header = local("header");
    let command = local("command");
    let username = local("username");
    let candidate = local("candidate");
    let parse_error = quote!(#crate_path::utils::command::ParseError);

    let legacy_header = quote! {
        match #header.split_once('@') {
            ::std::option::Option::None => ::std::result::Result::Ok(#header),
            ::std::option::Option::Some((#command, #username))
                if !#username.is_empty() && !#username.contains('@')
                    && #username.eq_ignore_ascii_case(#bot_name) =>
                ::std::result::Result::Ok(#command),
            ::std::option::Option::Some((_, #username)) =>
                ::std::result::Result::Err(#username),
        }
    };
    let wrong_bot = quote! {
        ::std::result::Result::Err(#parse_error::WrongBotName(#username.to_owned()))
    };

    // A literal route whose prefix contains (or forms) the separator cannot
    // be reached by splitting the whole input at its first separator.
    let all_names: Vec<_> = infos
        .iter()
        .flat_map(|info| {
            std::iter::once(info.get_prefixed_command())
                .chain(info.get_prefixed_aliases().into_iter().flatten())
        })
        .collect();
    let overlap_names: Vec<_> = all_names
        .iter()
        // '@' remains the destination delimiter, not a new literal prefix.
        .filter(|name| name.contains(command_separator) && !name.contains('@'))
        .collect();
    let select_route = if overlap_names.is_empty() {
        quote! {
            match #legacy_header {
                ::std::result::Result::Ok(#command) => (#command, #args),
                ::std::result::Result::Err(#username) => return #wrong_bot,
            }
        }
    } else {
        // Emit the same source that the isolated verifier extracts. Keep its
        // item names in the selection block, away from custom parser paths
        // and any caller-supplied tokens in the dispatch below.
        let route_policy: TokenStream = include_str!("command_route_policy.rs")
            .parse()
            .expect("canonical command route policy is valid Rust token syntax");
        let literal = local("literal");
        let tail = local("tail");
        let selected = local("selected");
        let legacy_key = local("legacy_key");
        let argument = local("argument");
        let destination = local("destination");
        let suffix = local("suffix");
        let parts = local("parts");
        quote! {{
            #route_policy

            let (#selected, #legacy_key) = match #legacy_header {
                ::std::result::Result::Ok(#command)
                    if [#(#all_names),*].contains(&#command) => {
                    (CommandRoute::Legacy((#command, #args, ::std::option::Option::None)), #command)
                }
                ::std::result::Result::Ok(#command) => (CommandRoute::Unknown, #command),
                ::std::result::Result::Err(#username) => (
                    CommandRoute::LegacyError((#username, #args, ::std::option::Option::None)),
                    #header,
                ),
            };

            let mut #selected = command_route_step(#selected, ::std::option::Option::None);
            if ::std::matches!(#selected, CommandRoute::Unknown) {
                for #literal in [#(#overlap_names),*] {
                    let ::std::option::Option::Some(#tail) = #text.strip_prefix(#literal) else {
                        continue;
                    };
                    let (#argument, #destination) = if #tail.is_empty() {
                        ("", ::std::option::Option::None)
                    } else if let ::std::option::Option::Some(#argument) =
                        #tail.strip_prefix(#command_separator)
                    {
                        (#argument, ::std::option::Option::None)
                    } else if #tail.starts_with('@') {
                        // The separator still wins over bot-suffix parsing.
                        let mut #parts = #tail.splitn(2, #command_separator);
                        let #suffix = #parts.next().unwrap();
                        let ::std::option::Option::Some(#destination) = #suffix.strip_prefix('@')
                        else {
                            continue;
                        };
                        (#parts.next().unwrap_or(""), ::std::option::Option::Some(#destination))
                    } else {
                        continue;
                    };
                    #selected = command_route_step(
                        #selected,
                        ::std::option::Option::Some((#literal, #argument, #destination)),
                    );
                    if ::std::matches!(#selected, CommandRoute::Ambiguous) {
                        break;
                    }
                }
            }

            match #selected {
                CommandRoute::Legacy((#command, #args, _)) => (#command, #args),
                CommandRoute::LegacyError((#username, _, _)) => return #wrong_bot,
                CommandRoute::Unique((#command, #args, #destination)) => {
                    if let ::std::option::Option::Some(#username) = #destination {
                        if #username.is_empty() || #username.contains('@')
                            || !#username.eq_ignore_ascii_case(#bot_name)
                        {
                            return #wrong_bot;
                        }
                    }
                    (#command, #args)
                }
                CommandRoute::Unknown | CommandRoute::Ambiguous => {
                    return ::std::result::Result::Err(
                        #parse_error::UnknownCommand(#legacy_key.to_owned()),
                    );
                }
            }
        }}
    };

    quote! {
        fn parse(
            #text: &str,
            #bot_name: &str,
        ) -> ::std::result::Result<Self, #parse_error> {
            use ::std::str::FromStr as _;

            let mut #words = #text.splitn(2, #command_separator);
            // Split iterators always have at least one item.
            let #header = #words.next().unwrap();
            let #args = #words.next().unwrap_or("");
            let (#command, #args) = #select_route;

            // Invoke the selected variant only once, outside route selection.
            // In particular, its argument error cannot start fallback.
            match #command {
                #(
                    #matching_values => ::std::result::Result::Ok(#variants_initialization),
                )*
                #(
                    #candidate if [#(#aliases),*].contains(&#candidate) =>
                        ::std::result::Result::Ok(#variants_initialization),
                )*
                _ => ::std::result::Result::Err(#parse_error::UnknownCommand(#command.to_owned())),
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
