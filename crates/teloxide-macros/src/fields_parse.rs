use proc_macro2::Ident;
use quote::quote;
use syn::{Fields, FieldsNamed, FieldsUnnamed, Type};

use crate::{attr::AttrValue, error::Result};

#[derive(Clone)]
pub(crate) enum ParserType {
    Default,
    Split { separator: Option<String> },
    Custom(syn::Path),
}

impl ParserType {
    pub fn parse(value: AttrValue) -> Result<Self> {
        value.expect(r#""default", "split", or a path to a custom parser function"#, |v| match v {
            AttrValue::Path(p) => Ok(ParserType::Custom(p)),
            AttrValue::Lit(syn::Lit::Str(ref l)) => match &*l.value() {
                "default" => Ok(ParserType::Default),
                "split" => Ok(ParserType::Split { separator: None }),
                _ => Err(v),
            },
            _ => Err(v),
        })
    }
}

pub(crate) struct ParserBindings {
    args: Ident,
    arguments: Ident,
    input: Ident,
    split: Ident,
    value: Ident,
    result: Ident,
}

impl ParserBindings {
    pub(crate) fn new(args: Ident, local: &mut impl FnMut(&str) -> Ident) -> Self {
        Self {
            args,
            arguments: local("arguments"),
            input: local("input"),
            split: local("split"),
            value: local("value"),
            result: local("result"),
        }
    }
}

pub(crate) fn impl_parse_args(
    fields: &Fields,
    self_variant: proc_macro2::TokenStream,
    parser: &ParserType,
    crate_path: &proc_macro2::TokenStream,
    bindings: &ParserBindings,
) -> proc_macro2::TokenStream {
    match fields {
        Fields::Unit => match parser {
            ParserType::Default => self_variant,
            _ => {
                let get_arguments =
                    create_parser(parser, std::iter::empty::<&Type>(), crate_path, bindings);
                let arguments = &bindings.arguments;
                quote! { { #get_arguments let _ = #arguments; #self_variant } }
            }
        },
        Fields::Unnamed(fields) => {
            impl_parse_args_unnamed(fields, self_variant, parser, crate_path, bindings)
        }
        Fields::Named(named) => {
            impl_parse_args_named(named, self_variant, parser, crate_path, bindings)
        }
    }
}

fn impl_parse_args_unnamed(
    data: &FieldsUnnamed,
    variant: proc_macro2::TokenStream,
    parser_type: &ParserType,
    crate_path: &proc_macro2::TokenStream,
    bindings: &ParserBindings,
) -> proc_macro2::TokenStream {
    let get_arguments =
        create_parser(parser_type, data.unnamed.iter().map(|f| &f.ty), crate_path, bindings);
    let arguments = &bindings.arguments;
    let iter = (0..data.unnamed.len()).map(syn::Index::from);
    let mut initialization = quote! {};
    for i in iter {
        initialization.extend(quote! { #arguments.#i, })
    }
    let res = quote! {
        {
            #get_arguments
            #variant(#initialization)
        }
    };
    res
}

fn impl_parse_args_named(
    data: &FieldsNamed,
    variant: proc_macro2::TokenStream,
    parser_type: &ParserType,
    crate_path: &proc_macro2::TokenStream,
    bindings: &ParserBindings,
) -> proc_macro2::TokenStream {
    let get_arguments =
        create_parser(parser_type, data.named.iter().map(|f| &f.ty), crate_path, bindings);
    let arguments = &bindings.arguments;
    let i = (0..).map(syn::Index::from);
    let name = data.named.iter().map(|f| f.ident.as_ref().unwrap());
    let res = quote! {
        {
            #get_arguments
            #variant { #(#name: #arguments.#i),* }
        }
    };
    res
}

fn create_parser<'a>(
    parser_type: &ParserType,
    mut types: impl ExactSizeIterator<Item = &'a Type>,
    crate_path: &proc_macro2::TokenStream,
    bindings: &ParserBindings,
) -> proc_macro2::TokenStream {
    let ParserBindings { args, arguments, input, result, .. } = bindings;
    let function_to_parse = match parser_type {
        ParserType::Default => match types.len() {
            1 => {
                let ty = types.next().unwrap();
                quote! {
                    (
                        |#input: &::std::primitive::str| {
                            let #result = <#ty>::from_str(#input)
                                .map_err(::std::convert::Into::into)
                                .map_err(#crate_path::utils::command::ParseError::IncorrectFormat)?;

                            ::std::result::Result::Ok((#result,))
                        }
                    )
                }
            }
            _ => {
                quote! { ::std::compile_error!("Default parser works only with exactly 1 field") }
            }
        },
        ParserType::Split { separator } => parser_with_separator(
            &separator.clone().unwrap_or_else(|| " ".to_owned()),
            types,
            crate_path,
            bindings,
        ),
        ParserType::Custom(path) => quote! { #path },
    };

    // Default/Split parsers borrow the argument slice; only the
    // documented custom-parser contract `fn(String)` allocates, here.
    let call_args = match parser_type {
        ParserType::Custom(_) => quote! { #args.to_owned() },
        ParserType::Default | ParserType::Split { .. } => quote! { #args },
    };
    quote! {
        let #arguments = #function_to_parse(#call_args)?;
    }
}

fn parser_with_separator<'a>(
    separator: &str,
    types: impl ExactSizeIterator<Item = &'a Type>,
    crate_path: &proc_macro2::TokenStream,
    bindings: &ParserBindings,
) -> proc_macro2::TokenStream {
    let ParserBindings { input, split, value, result, .. } = bindings;
    let expected = types.len();
    let whitespace_separator = !separator.is_empty() && separator.trim().is_empty();
    let zero_arguments = if whitespace_separator {
        quote! { #input.trim().is_empty() }
    } else {
        quote! { #input.is_empty() }
    };
    let accept_empty_unit = if expected == 0 {
        quote! { if #zero_arguments { return ::std::result::Result::Ok(()); } }
    } else {
        quote! {}
    };
    let res = {
        let found = 0usize..;
        quote! {
            (
                #(
                    {
                        let #value = #split.next().ok_or_else(|| #crate_path::utils::command::ParseError::TooFewArguments {
                            expected: #expected,
                            found: #found,
                            message: ::std::fmt::format(::std::format_args!(
                                "Expected but not found arg number {}", #found + 1,
                            )),
                        })?;

                        <#types>::from_str(#value)
                            .map_err(::std::convert::Into::into)
                            .map_err(#crate_path::utils::command::ParseError::IncorrectFormat)?
                    },
                )*
            )
        }
    };

    let parse = quote! {
        (
            |#input: &::std::primitive::str| {
                let mut #split = #input.split(#separator);

                let #result = #res;

                match #split.next() {
                    ::std::option::Option::Some(#value) if !#input.is_empty() => ::std::result::Result::Err(#crate_path::utils::command::ParseError::TooManyArguments {
                        expected: #expected,
                        found: #expected + 1 + #split.count(),
                        message: ::std::fmt::format(::std::format_args!("Excess argument: {}", #value)),
                    }),
                    _ => ::std::result::Result::Ok(#result)
                }
            }
        )
    };

    // Keep the original tokenization and run the original parser once.
    // FromStr (including through aliases) can legitimately accept "".
    quote! {
        (
            |#input: &::std::primitive::str| {
                #accept_empty_unit
                let #value = #zero_arguments;
                let #result = #parse(#input);
                if #value {
                    #result.map_err(|_| #crate_path::utils::command::ParseError::TooFewArguments {
                        expected: #expected,
                        found: 0,
                        message: ::std::string::String::from("Expected but not found arg number 1"),
                    })
                } else {
                    #result
                }
            }
        )
    }
}
