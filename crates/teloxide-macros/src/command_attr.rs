use crate::{
    attr::{fold_attrs, Attr, AttrValue},
    error::compile_error_at,
    fields_parse::ParserType,
    rename_rules::RenameRule,
    Result,
};

use proc_macro2::Span;
use syn::Attribute;

/// All attributes that can be used for `derive(BotCommands)`
pub(crate) struct CommandAttrs {
    pub prefix: Option<(String, Span)>,
    /// The bool is true if the description contains a doc comment
    pub description: Option<(String, bool, Span)>,
    pub rename_rule: Option<(RenameRule, Span)>,
    pub rename: Option<(String, Span)>,
    pub aliases: Option<(Vec<String>, Span)>,
    pub parser: Option<(ParserType, Span)>,
    pub separator: Option<(String, Span)>,
    pub command_separator: Option<(String, Span)>,
    pub hide: Option<((), Span)>,
    pub hide_aliases: Option<((), Span)>,
}

/// A single k/v attribute for `BotCommands` derive macro.
///
/// For example:
/// ```text
///   #[command(prefix = "!", rename_rule = "snake_case")]
///            /^^^^^^^^^^^^  ^^^^^^^^^^^^^^^^^^^^^^^^^^---- CommandAttr { kind: RenameRule(SnakeCase) }
///            |
///            CommandAttr { kind: Prefix("!") }
/// ```
struct CommandAttr {
    kind: CommandAttrKind,
    sp: Span,
}

/// Kind of [`CommandAttr`].
enum CommandAttrKind {
    Prefix(String),
    /// Description of the command. and if its doc comment or not
    Description(String, bool),
    RenameRule(RenameRule),
    Rename(String),
    Aliases(Vec<String>),
    ParseWith(ParserType),
    Separator(String),
    CommandSeparator(String),
    Hide,
    HideAliases,
}

fn is_literal_doc_comment(attr: &Attribute) -> bool {
    is_doc_comment(attr)
        && matches!(
            attr.meta.require_name_value().map(|attribute| &attribute.value),
            Ok(syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(_), .. }))
        )
}

impl CommandAttrs {
    pub fn from_attributes(attributes: &[Attribute]) -> Result<Self> {
        use CommandAttrKind::*;

        // `#[doc = ...]` values other than string literals (for example
        // `include_str!` or `concat!` expressions) cannot be read as
        // descriptions without evaluating them in the proc macro, so they
        // are deliberately ignored here; an explicit
        // `#[command(description = "...")]` still applies. Other doc forms
        // (`#[doc(hidden)]`) are left for rustc.
        fold_attrs(
            attributes,
            |attr| is_command_attribute(attr) || is_literal_doc_comment(attr),
            CommandAttr::parse,
            Self {
                prefix: None,
                description: None,
                rename_rule: None,
                rename: None,
                aliases: None,
                parser: None,
                separator: None,
                command_separator: None,
                hide: None,
                hide_aliases: None,
            },
            |mut this, attr| {
                fn insert<T>(opt: &mut Option<(T, Span)>, x: T, sp: Span) -> Result<()> {
                    match opt {
                        slot @ None => {
                            *slot = Some((x, sp));
                            Ok(())
                        }
                        Some(_) => Err(compile_error_at("duplicate attribute", sp)),
                    }
                }

                fn join_string(opt: &mut Option<(String, bool, Span)>, new_str: &str, sp: Span) {
                    match opt {
                        slot @ None => {
                            *slot = Some((new_str.to_owned(), false, sp));
                        }
                        Some((old_str, ..)) => {
                            *old_str = format!("{old_str}\n{new_str}");
                        }
                    }
                }

                match attr.kind {
                    Prefix(p) => insert(&mut this.prefix, p, attr.sp),
                    Description(d, is_doc) => {
                        join_string(
                            &mut this.description,
                            // Sometimes doc comments include a space before them, this removes it
                            d.strip_prefix(' ').unwrap_or(&d),
                            attr.sp,
                        );
                        if is_doc {
                            if let Some((_, is_doc, _)) = &mut this.description {
                                *is_doc = true;
                            }
                        }
                        Ok(())
                    }
                    RenameRule(r) => insert(&mut this.rename_rule, r, attr.sp),
                    Rename(r) => insert(&mut this.rename, r, attr.sp),
                    Aliases(a) => insert(&mut this.aliases, a, attr.sp),
                    ParseWith(p) => insert(&mut this.parser, p, attr.sp),
                    Separator(s) => insert(&mut this.separator, s, attr.sp),
                    CommandSeparator(s) => insert(&mut this.command_separator, s, attr.sp),
                    Hide => insert(&mut this.hide, (), attr.sp),
                    HideAliases => insert(&mut this.hide_aliases, (), attr.sp),
                }?;

                Ok(this)
            },
        )
    }
}

impl CommandAttr {
    fn parse(attr: Attr) -> Result<Self> {
        use CommandAttrKind::*;

        let sp = attr.span();
        let Attr { mut key, value } = attr;

        let outermost_key = key.pop().unwrap(); // `Attr`'s invariants ensure `key.len() > 0`

        let kind = match &*outermost_key.to_string() {
            "doc" => {
                if let Some(unexpected_key) = key.last() {
                    return Err(compile_error_at(
                        "`doc` can't have nested attributes",
                        unexpected_key.span(),
                    ));
                }

                Description(value.expect_string()?, true)
            }

            "command" => {
                let Some(attr) = key.pop() else {
                    return Err(compile_error_at(
                        "expected an attribute name",
                        outermost_key.span(),
                    ));
                };

                if let Some(unexpected_key) = key.last() {
                    return Err(compile_error_at(
                        &format!("{attr} can't have nested attributes"),
                        unexpected_key.span(),
                    ));
                }

                match &*attr.to_string() {
                    "prefix" => Prefix(value.expect_string()?),
                    "description" => Description(value.expect_string()?, false),
                    "rename_rule" => {
                        RenameRule(value.expect_string().and_then(|r| self::RenameRule::parse(&r))?)
                    }
                    "rename" => {
                        let value = value.expect_string()?;
                        if value.is_empty() {
                            return Err(compile_error_at("`rename` must not be empty", sp));
                        }
                        Rename(value)
                    }
                    "parse_with" => ParseWith(ParserType::parse(value)?),
                    "separator" => {
                        let value = value.expect_string()?;
                        if value.is_empty() {
                            return Err(compile_error_at("`separator` must not be empty", sp));
                        }
                        Separator(value)
                    }
                    "command_separator" => {
                        let value = value.expect_string()?;
                        if value.is_empty() {
                            return Err(compile_error_at(
                                "`command_separator` must not be empty",
                                sp,
                            ));
                        }
                        CommandSeparator(value)
                    }
                    "hide" => value.expect_none("hide").map(|_| Hide)?,
                    "hide_aliases" => value.expect_none("hide_aliases").map(|_| HideAliases)?,
                    "alias" => {
                        let value = value.expect_string()?;
                        if value.is_empty() {
                            return Err(compile_error_at("`alias` must not be empty", sp));
                        }
                        Aliases(vec![value])
                    }
                    "aliases" => {
                        let values: Vec<String> = value
                            .expect_array()?
                            .into_iter()
                            .map(AttrValue::expect_string)
                            .collect::<Result<_>>()?;
                        if values.iter().any(|a| a.is_empty()) {
                            return Err(compile_error_at(
                                "`aliases` must not contain empty entries",
                                sp,
                            ));
                        }
                        Aliases(values)
                    }
                    _ => {
                        return Err(compile_error_at(
                            "unexpected attribute name (expected one of `prefix`, `description`, \
                             `rename`, `parse_with`, `separator`, `hide`, `alias` and `aliases`",
                            attr.span(),
                        ))
                    }
                }
            }

            _ => {
                return Err(compile_error_at(
                    "unexpected attribute (expected `command` or `doc`)",
                    outermost_key.span(),
                ))
            }
        };

        Ok(Self { kind, sp })
    }
}

fn is_command_attribute(a: &Attribute) -> bool {
    matches!(a.path().get_ident(), Some(ident) if ident == "command")
}

pub(crate) fn match_separator(
    parser: &mut ParserType,
    separator: Option<(String, Span)>,
) -> Result<()> {
    match (parser, separator) {
        (ParserType::Split { separator }, Some((s, _))) => *separator = Some(s),
        (ParserType::Default, Some((_, sp))) => {
            return Err(compile_error_at(
                "`separator` can only be used with `parse_with = \"split\"`",
                sp,
            ))
        }
        (ParserType::Custom(_), Some((_, sp))) => {
            return Err(compile_error_at(
                "`separator` can only be used with `parse_with = \"split\"`",
                sp,
            ))
        }
        (_, None) => {}
    }

    Ok(())
}

fn is_doc_comment(a: &Attribute) -> bool {
    matches!(
        a.path().get_ident(),
        Some(ident) if ident == "doc" && a.meta.require_name_value().is_ok()
    )
}
