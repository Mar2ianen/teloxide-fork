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

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Ident, Span, TokenStream, TokenTree};
use quote::{quote, quote_spanned};
use syn::{ext::IdentExt, DeriveInput};

/// The path the generated code uses to refer to the `teloxide` runtime
/// crate, resolved once per expansion: a renamed dependency keeps working,
/// and a caller-local `teloxide` module cannot shadow the absolute path.
fn teloxide_crate_path() -> TokenStream {
    match proc_macro_crate::crate_name("teloxide") {
        // The package also contains examples and doctests, where `crate`
        // is not the library. The library provides this same absolute alias.
        Ok(proc_macro_crate::FoundCrate::Itself) | Err(_) => quote!(::teloxide),
        Ok(proc_macro_crate::FoundCrate::Name(name)) => {
            let ident = syn::Ident::new(&name, proc_macro2::Span::call_site());
            quote!(::#ident)
        }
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
    let crate_path = teloxide_crate_path();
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
            let command = Command::new(&name, &variant.attrs, &command_enum)?;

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

    let variant_spans: Vec<Span> =
        data_enum.variants.iter().map(|variant| variant.ident.span()).collect();
    validate_unique_command_names(&var_info, &variant_spans)?;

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

/// Rejects command names and aliases that would shadow each other in the
/// generated `parse` match (name arms are emitted before alias guards, so a
/// duplicated key silently makes the later arm unreachable), as well as
/// duplicate `bot_commands()` registrations (Telegram rejects a command
/// list containing duplicate names wholesale). `variant_spans` must align
/// with `infos`; alias duplicates are reported at the alias span.
fn validate_unique_command_names(infos: &[Command], variant_spans: &[Span]) -> Result<()> {
    let mut parse_keys: BTreeMap<String, Span> = BTreeMap::new();
    let mut registrations: BTreeMap<String, Span> = BTreeMap::new();

    for (command, variant_span) in infos.iter().zip(variant_spans) {
        let mut keys = vec![(command.get_prefixed_command(), *variant_span)];
        if let Some((_, alias_span)) = &command.aliases {
            keys.extend(
                command
                    .get_prefixed_aliases()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|alias| (alias, *alias_span)),
            );
        }
        for (key, span) in keys {
            if parse_keys.insert(key.clone(), span).is_some() {
                return Err(compile_error_at(
                    &format!(
                        "duplicate command `{key}`: command names and aliases must be unique \
                         across variants"
                    ),
                    span,
                ));
            }
        }

        if command.description_is_enabled() {
            let name = registration_name(&command.prefix, command.name.clone());
            if registrations.insert(name.clone(), *variant_span).is_some() {
                return Err(compile_error_at(
                    &format!(
                        "duplicate command name `{name}`: `bot_commands()` would register this \
                         name more than once"
                    ),
                    *variant_span,
                ));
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

            let #args = #words.next().unwrap_or("").to_owned();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fields_parse::ParserType;

    fn command(name: &str, prefix: &str, aliases: &[&str], hidden: bool) -> Command {
        Command {
            prefix: prefix.to_owned(),
            description: None,
            name: name.to_owned(),
            aliases: (!aliases.is_empty()).then(|| {
                (aliases.iter().map(|alias| (*alias).to_owned()).collect(), Span::call_site())
            }),
            parser: ParserType::Default,
            hidden,
            hidden_aliases: false,
        }
    }

    fn validate(infos: &[Command]) -> Result<()> {
        let spans = vec![Span::call_site(); infos.len()];
        validate_unique_command_names(infos, &spans)
    }

    #[test]
    fn unique_names_and_aliases_are_accepted() {
        let infos = [
            command("help", "/", &["h"], false),
            command("start", "/", &[], false),
            // Same bare name with a different prefix parses distinctly and
            // is hidden, so it is not registered a second time.
            command("help", "!", &[], true),
        ];
        assert!(validate(&infos).is_ok());
    }

    #[test]
    fn alias_shadowing_another_command_name_is_rejected() {
        let infos = [command("help", "/", &[], false), command("start", "/", &["help"], false)];
        let error = validate(&infos).unwrap_err();
        assert!(format!("{error:?}").contains("duplicate command `/help`"));
    }

    #[test]
    fn duplicate_alias_within_one_variant_is_rejected() {
        let infos = [command("help", "/", &["h", "h"], false)];
        assert!(validate(&infos).is_err());
    }

    #[test]
    fn duplicate_command_names_are_rejected() {
        let infos = [command("help", "/", &[], false), command("help", "/", &[], false)];
        assert!(validate(&infos).is_err());
    }

    #[test]
    fn duplicate_registration_names_with_different_prefixes_are_rejected() {
        // Parse keys (`/help` vs `!help`) differ, but both visible variants
        // would register the bare name `help` with Telegram.
        let infos = [command("help", "/", &[], false), command("help", "!", &[], false)];
        let error = validate(&infos).unwrap_err();
        assert!(format!("{error:?}").contains("duplicate command name `help`"));
    }
}
