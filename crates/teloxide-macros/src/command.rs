use proc_macro2::Span;

use crate::{
    command_attr::{match_separator, CommandAttrs},
    command_enum::CommandEnum,
    error::compile_error_at,
    fields_parse::ParserType,
    Result,
};

pub(crate) struct Command {
    /// Prefix of this command, for example "/".
    pub prefix: String,
    /// Description for the command.
    /// The bool is true if the description contains a doc comment.
    pub description: Option<(String, bool, Span)>,
    /// Name of the command, with all renames already applied.
    pub name: String,
    pub name_span: Span,
    /// The aliases of the command.
    pub aliases: Option<(Vec<String>, Span)>,
    /// Parser for arguments of this command.
    pub parser: ParserType,
    /// Whether the command is hidden from the help message.
    pub hidden: bool,
    /// Whether the aliases of the command are hidden from the help message.
    pub hidden_aliases: bool,
}

impl Command {
    pub fn new(
        name: &str,
        variant_span: Span,
        attributes: &[syn::Attribute],
        global_options: &CommandEnum,
    ) -> Result<Self> {
        let attrs = CommandAttrs::from_attributes(attributes)?;
        let CommandAttrs {
            prefix,
            description,
            rename_rule,
            rename,
            aliases,
            parser,
            separator,
            command_separator,
            hide,
            hide_aliases,
        } = attrs;

        if let Some((_, sp)) = command_separator {
            return Err(compile_error_at(
                "`command_separator` can only be applied to the enum, not to individual variants",
                sp,
            ));
        }

        let name_span = rename
            .as_ref()
            .map(|(_, span)| *span)
            .or_else(|| rename_rule.as_ref().map(|(_, span)| *span))
            .unwrap_or(variant_span);
        let name = match (rename, rename_rule) {
            (Some((rename, _)), None) => rename,
            (Some(_), Some((_, sp))) => {
                return Err(compile_error_at(
                    "`rename_rule` can't be applied to `rename`-d variant",
                    sp,
                ))
            }
            (None, Some((rule, _))) => rule.apply(name),
            (None, None) => global_options.rename_rule.apply(name),
        };

        let validate = |value: &str, span: Span, kind: &str| {
            if value.is_empty()
                || value.contains('@')
                || value.contains(&global_options.command_separator)
            {
                return Err(compile_error_at(
                    &format!(
                        "`{kind}` must be nonempty and must not contain `@` or the command \
                         separator"
                    ),
                    span,
                ));
            }
            Ok(())
        };
        validate(&name, name_span, "command name")?;
        let aliases = if let Some((aliases, span)) = aliases {
            let mut seen = std::collections::HashSet::new();
            let mut unique = Vec::new();
            for alias in aliases {
                validate(&alias, span, "alias")?;
                if alias != name && seen.insert(alias.clone()) {
                    unique.push(alias);
                }
            }
            Some((unique, span))
        } else {
            None
        };

        let prefix = prefix.map(|(p, _)| p).unwrap_or_else(|| global_options.prefix.clone());
        let mut parser =
            parser.map(|(p, _)| p).unwrap_or_else(|| global_options.parser_type.clone());
        match_separator(&mut parser, separator)?;
        let hidden = hide.is_some();
        let hidden_aliases = hide_aliases.is_some();

        Ok(Self { prefix, description, parser, name, name_span, aliases, hidden, hidden_aliases })
    }

    pub fn get_prefixed_command(&self) -> String {
        let Self { prefix, name, .. } = self;
        format!("{prefix}{name}")
    }

    pub fn aliases_span(&self) -> Span {
        self.aliases.as_ref().map(|(_, span)| *span).unwrap_or(self.name_span)
    }

    pub fn get_prefixed_aliases(&self) -> Option<Vec<String>> {
        let Self { prefix, aliases, .. } = self;
        aliases
            .as_ref()
            .map(|(aliases, _)| aliases.iter().map(|alias| format!("{prefix}{alias}")).collect())
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_ref().map(|(d, ..)| &**d)
    }

    pub fn contains_doc_comment(&self) -> bool {
        self.description.as_ref().map(|(_, is_doc, ..)| *is_doc).unwrap_or(false)
    }

    pub(crate) fn description_is_enabled(&self) -> bool {
        // FIXME: remove the first, `== "off"`, check eventually
        !((self.description() == Some("off") && !self.contains_doc_comment()) || self.hidden)
    }

    pub(crate) fn deprecated_description_off_span(&self) -> Option<Span> {
        self.description
            .as_ref()
            .filter(|(d, ..)| d == "off" && !self.contains_doc_comment())
            .map(|&(.., span)| span)
    }
}
