use quote::quote;
use syn::{Fields, FieldsNamed, FieldsUnnamed, Type};

use crate::{attr::AttrValue, error::Result, local_ident};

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

pub(crate) fn impl_parse_args(
    fields: &Fields,
    self_variant: proc_macro2::TokenStream,
    parser: &ParserType,
    crate_path: &proc_macro2::TokenStream,
    hygiene_suffix: &str,
) -> proc_macro2::TokenStream {
    match fields {
        Fields::Unit => self_variant,
        Fields::Unnamed(fields) => {
            impl_parse_args_unnamed(fields, self_variant, parser, crate_path, hygiene_suffix)
        }
        Fields::Named(named) => {
            impl_parse_args_named(named, self_variant, parser, crate_path, hygiene_suffix)
        }
    }
}

pub(crate) fn impl_parse_args_unnamed(
    data: &FieldsUnnamed,
    variant: proc_macro2::TokenStream,
    parser_type: &ParserType,
    crate_path: &proc_macro2::TokenStream,
    hygiene_suffix: &str,
) -> proc_macro2::TokenStream {
    let get_arguments =
        create_parser(parser_type, data.unnamed.iter().map(|f| &f.ty), crate_path, hygiene_suffix);
    let iter = (0..data.unnamed.len()).map(syn::Index::from);
    let arguments = local_ident("arguments", hygiene_suffix);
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

pub(crate) fn impl_parse_args_named(
    data: &FieldsNamed,
    variant: proc_macro2::TokenStream,
    parser_type: &ParserType,
    crate_path: &proc_macro2::TokenStream,
    hygiene_suffix: &str,
) -> proc_macro2::TokenStream {
    let get_arguments =
        create_parser(parser_type, data.named.iter().map(|f| &f.ty), crate_path, hygiene_suffix);
    let i = (0..).map(syn::Index::from);
    let name = data.named.iter().map(|f| f.ident.as_ref().unwrap());
    let arguments = local_ident("arguments", hygiene_suffix);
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
    hygiene_suffix: &str,
) -> proc_macro2::TokenStream {
    let function_to_parse = match parser_type {
        ParserType::Default => match types.len() {
            1 => {
                let ty = types.next().unwrap();
                let s = local_ident("s", hygiene_suffix);
                let res = local_ident("res", hygiene_suffix);
                quote! {
                    (
                        |#s: ::std::string::String| {
                            let #res = <#ty>::from_str(&#s)
                                .map_err(::std::convert::Into::into)
                                .map_err(#crate_path::utils::command::ParseError::IncorrectFormat)?;

                            ::std::result::Result::Ok((#res,))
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
            hygiene_suffix,
        ),
        ParserType::Custom(path) => quote! { #path },
    };

    let arguments = local_ident("arguments", hygiene_suffix);
    let args = local_ident("args", hygiene_suffix);
    quote! {
        let #arguments = #function_to_parse(#args)?;
    }
}

fn parser_with_separator<'a>(
    separator: &str,
    types: impl ExactSizeIterator<Item = &'a Type>,
    crate_path: &proc_macro2::TokenStream,
    hygiene_suffix: &str,
) -> proc_macro2::TokenStream {
    let expected = types.len();
    let s = local_ident("s", hygiene_suffix);
    let splitted = local_ident("splitted", hygiene_suffix);
    let res = {
        let found = 0usize..;
        quote! {
            (
                #(
                    {
                        let #s = #splitted.next().ok_or_else(|| #crate_path::utils::command::ParseError::TooFewArguments {
                            expected: #expected,
                            found: #found,
                            message: format!("Expected but not found arg number {}", #found + 1),
                        })?;

                        <#types>::from_str(#s)
                            .map_err(::std::convert::Into::into)
                            .map_err(#crate_path::utils::command::ParseError::IncorrectFormat)?
                    },
                )*
            )
        }
    };

    let res_ident = local_ident("res", hygiene_suffix);
    let d = local_ident("d", hygiene_suffix);
    let res = quote! {
        (
            |#s: ::std::string::String| {
                let mut #splitted = #s.split(#separator);

                let #res_ident = #res;

                match #splitted.next() {
                    ::std::option::Option::Some(#d) if !#s.is_empty() => ::std::result::Result::Err(#crate_path::utils::command::ParseError::TooManyArguments {
                        expected: #expected,
                        found: #expected + 1 + #splitted.count(),
                        message: format!("Excess argument: {}", #d),
                    }),
                    _ => ::std::result::Result::Ok(#res_ident)
                }
            }
        )
    };

    res
}
