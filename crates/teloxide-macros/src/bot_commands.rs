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

/// The path the generated code uses to refer to the `teloxide` runtime
/// crate, resolved once per expansion: a renamed dependency keeps working,
/// and a caller-local `teloxide` module cannot shadow the absolute path.
fn teloxide_crate_path() -> Result<TokenStream> {
    match proc_macro_crate::crate_name("teloxide") {
        // The package also contains examples and doctests, where `crate`
        // is not the library. The library provides this same absolute alias.
        Ok(proc_macro_crate::FoundCrate::Itself) => Ok(quote!(::teloxide)),
        Ok(proc_macro_crate::FoundCrate::Name(name)) => {
            let ident = syn::Ident::new(&name, proc_macro2::Span::call_site());
            Ok(quote!(::#ident))
        }
        // `teloxide` is not a direct dependency of the crate being
        // compiled (e.g. only re-exported through a middle crate):
        // `::teloxide` paths would not resolve (E0433, misleadingly
        // suggesting `std` items). Diagnose the missing direct
        // dependency instead (#535). Other lookup failures (no
        // manifest available in this context) keep the historical
        // `::teloxide` fallback.
        Err(proc_macro_crate::Error::CrateNotFound { .. }) => Err(compile_error_at(
            "the `BotCommands` derive requires a direct `teloxide` dependency: generated code \
             refers to `::teloxide` paths, which do not resolve when `teloxide` is only available \
             transitively through a re-exporting crate. Add `teloxide` to your crate's \
             [dependencies].",
            proc_macro2::Span::call_site(),
        )),
        Err(_) => Ok(quote!(::teloxide)),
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

    quote! {
        fn parse(
            #text: &str,
            #bot_name: &str,
        ) -> ::std::result::Result<Self, #parse_error> {
            use ::std::str::FromStr as _;

            let mut #words = #text.splitn(2, #command_separator);
            // Split iterators always have at least one item.
            let #header = #words.next().unwrap();
            let #command = match #header.split_once('@') {
                ::std::option::Option::None => #header,
                ::std::option::Option::Some((#command, #username))
                    if !#username.is_empty() && !#username.contains('@')
                        && #username.eq_ignore_ascii_case(#bot_name) => #command,
                ::std::option::Option::Some((_, #username)) =>
                    return ::std::result::Result::Err(#parse_error::WrongBotName(
                        #username.to_owned(),
                    )),
            };

            let #args = #words.next().unwrap_or("");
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
