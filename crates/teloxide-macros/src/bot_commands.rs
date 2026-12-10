use crate::{
    command::Command, command_enum::CommandEnum, command_name::registration_name, compile_error,
    fields_parse::impl_parse_args, unzip::Unzip, Result,
};

use proc_macro2::TokenStream;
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

pub(crate) fn bot_commands_impl(input: DeriveInput) -> Result<TokenStream> {
    let crate_path = teloxide_crate_path();
    let hygiene_suffix = crate::hygiene_suffix(input.ident.span());
    let data_enum = get_enum_data(&input)?;
    let command_enum = CommandEnum::from_attributes(&input.attrs)?;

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
                &hygiene_suffix,
            );

            Ok((parse, command))
        })
        .collect::<Result<Unzip<Vec<_>, Vec<_>>>>()?;

    let type_name = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    let fn_descriptions = impl_descriptions(&var_info, &command_enum, &crate_path);
    let fn_parse = impl_parse(
        &var_info,
        &var_init,
        &command_enum.command_separator,
        &crate_path,
        &hygiene_suffix,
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

fn impl_commands(infos: &[Command], crate_path: &TokenStream) -> TokenStream {
    let commands = infos.iter().filter(|command| command.description_is_enabled()).map(|command| {
        let name = registration_name(&command.prefix, command.name.clone());
        let description = command.description().unwrap_or_default();
        quote! { BotCommand::new(#name, #description) }
    });

    quote! {
        fn bot_commands() -> ::std::vec::Vec<#crate_path::types::BotCommand> {
            use #crate_path::types::BotCommand;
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
        fn descriptions() -> #crate_path::utils::command::CommandDescriptions<'static> {
            use #crate_path::utils::command::{CommandDescriptions, CommandDescription};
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
    variants_initialization: &[TokenStream],
    command_separator: &str,
    crate_path: &TokenStream,
    hygiene_suffix: &str,
) -> TokenStream {
    let matching_values = infos.iter().map(|c| c.get_prefixed_command());
    let aliases = infos.iter().map(|c| c.get_prefixed_aliases().unwrap_or_default());

    // Generated locals carry the expansion-unique hygiene suffix so they
    // cannot collide with caller const generic parameters (see
    // `local_ident`).
    let s = crate::local_ident("s", hygiene_suffix);
    let bot_name = crate::local_ident("bot_name", hygiene_suffix);
    let words = crate::local_ident("words", hygiene_suffix);
    let header = crate::local_ident("header", hygiene_suffix);
    let command = crate::local_ident("command", hygiene_suffix);
    let username = crate::local_ident("username", hygiene_suffix);
    let args = crate::local_ident("args", hygiene_suffix);
    let alias = crate::local_ident("c", hygiene_suffix);

    quote! {
         fn parse(#s: &str, #bot_name: &str) -> ::std::result::Result<Self, #crate_path::utils::command::ParseError> {
              // FIXME: we should probably just call a helper function from `teloxide`, instead of parsing command syntax ourselves
              use std::str::FromStr;
              use #crate_path::utils::command::ParseError;

              // 2 is used to only split once (=> in two parts),
              // we only need to split the command and the rest of arguments.
              let mut #words = #s.splitn(2, #command_separator);

              // Unwrap: split iterators always have at least one item
              let #header = #words.next().unwrap();
              let #command = match #header.split_once('@') {
                  ::std::option::Option::None => #header,
                  ::std::option::Option::Some((#command, #username))
                      if !#username.is_empty() && !#username.contains('@')
                          && #username.eq_ignore_ascii_case(#bot_name) => #command,
                  ::std::option::Option::Some((_, #username)) =>
                      return ::std::result::Result::Err(ParseError::WrongBotName(#username.to_owned())),
              };

              let #args = #words.next().unwrap_or("").to_owned();
              match #command {
                   #(
                        #matching_values => Ok(#variants_initialization),
                   )*
                   #(
                        #alias if [#(#aliases),*].contains(&#alias) => Ok(#variants_initialization),
                   )*
                   _ => ::std::result::Result::Err(ParseError::UnknownCommand(#command.to_owned())),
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
