use std::collections::HashSet;

use crate::codegen::{patch::escape_kw, schema, schema_check::api_schema::*};
use derive_more::derive::Display;

#[derive(Debug, Display)]
enum ApiCheckError {
    #[display("Method `{method}` does not exist in schema.ron")]
    MethodDoesNotExist { method: String },
    #[display(
        "Method `{method}` exists in the generated schema but is absent from the check schema"
    )]
    MethodIsNotChecked { method: String },
    #[display("Method `{method}` does not have `{param}` parameter")]
    ParamDoesNotExist { method: String, param: String },
    #[display(
        "Method `{method}` and sibling `{sibling}` have something different in `{param}` param."
    )]
    SiblingParamsDontMatch { method: String, sibling: String, param: String },
    #[display(
        "Method `{method}` has a sibling `{fake_sibling}`, but `{fake_sibling}` doesn't have \
         `{method}` as a sibling."
    )]
    SiblingsDontMatch { method: String, fake_sibling: String },
    #[display("Method `{method}` has required `{param}` parameter, when it is not required")]
    ParamIsNotRequired { method: String, param: String },
    #[display("Method `{method}` has optional `{param}` parameter, when it is not optional")]
    ParamIsNotOptional { method: String, param: String },
    #[display(
        "`{param}` parameter of method `{method}` has a number type that can't fit all the \
         possible values. The limit is `{param_limit}`, but values go up to `{actual_limit}`"
    )]
    ParamIsTooRestrictive { method: String, param: String, param_limit: i64, actual_limit: i64 }, /* Limit can't be higher than i64 ever */
    #[display(
        "`{param}` parameter of method `{method}` is of type `{raw_type}`, but the actual type is \
         `{actual_type}`"
    )]
    ParamRawTyDoesNotMatch { method: String, param: String, raw_type: String, actual_type: String },
    #[display(
        "`{param}` parameter of method `{method}` is of type [{raw_type:?}], but the actual type \
         is [{actual_type:?}]"
    )]
    ParamTyDoesNotMatch { method: String, param: String, raw_type: schema::Type, actual_type: Kind },
    #[display(
        "Method `{method}` has a link to TBA {doc_link}, but the actual link is {actual_doc_link}"
    )]
    MethodDocLinkDoesNotMatch { method: String, doc_link: String, actual_doc_link: String },
    #[display(
        "Method `{method}` has two params `{param1}` and `{param2}` that are usually split up \
         into siblings"
    )]
    ParamsShouldBeSiblings { method: String, param1: String, param2: String },
}

#[derive(Debug, Clone, PartialEq)]
enum Exception {
    MethodField { method: String, param: String },
    FieldType { ron_raw_type: String, actual_type: String },
    SiblingParam { param: String },
    Requiredness { method: String, param: String },
    // Teloxide-synthetic method with no documented HTML source
    // (sibling *Inline splits, aliases); emitted from override data.
    SyntheticMethod { method: String },
}

#[derive(Debug, Clone, PartialEq)]
struct Exceptions {
    exceptions: Vec<Exception>,
}

impl Exceptions {
    fn new(exceptions: Vec<Exception>) -> Self {
        Self { exceptions }
    }

    fn extend(&mut self, exceptions: Vec<Exception>) {
        self.exceptions.extend(exceptions);
    }

    fn is_method_field_exception(&self, method: String, param: String) -> bool {
        self.exceptions.contains(&Exception::MethodField { method, param })
    }

    fn is_field_type_exception(&self, ron_raw_type: String, actual_type: String) -> bool {
        self.exceptions.contains(&Exception::FieldType { ron_raw_type, actual_type })
    }

    fn is_sibling_param_exception(&self, param: String) -> bool {
        self.exceptions.contains(&Exception::SiblingParam { param })
    }

    fn is_requiredness_exception(&self, method: String, param: String) -> bool {
        self.exceptions.contains(&Exception::Requiredness { method, param })
    }

    fn is_synthetic_method_exception(&self, method: String) -> bool {
        self.exceptions.contains(&Exception::SyntheticMethod { method })
    }
}

#[derive(Debug, Clone, PartialEq)]
struct UsuallySiblings {
    params: Vec<(String, String)>,
}

impl UsuallySiblings {
    fn new(params: Vec<(String, String)>) -> Self {
        Self { params }
    }
}

fn find_ron_method_by_name(name: &str, schema: &schema::Schema) -> Option<schema::Method> {
    schema.methods.iter().find(|x| x.names.0 == name).cloned()
}

fn find_ron_param_by_name(name: &str, method: &schema::Method) -> Option<schema::Param> {
    method.params.iter().find(|x| x.name == name).cloned()
}

// This function checks both sibling methods and insures that the sibling status
// is correct
fn check_ron_siblings(
    ron_method: &schema::Method,
    ron_sibling_method: &schema::Method,
    method: &ApiMethod,
    errors: &mut Vec<ApiCheckError>,
    exceptions: &Exceptions,
) {
    check_ron_method_meta(ron_method, method, errors, exceptions);
    check_ron_method_meta(ron_sibling_method, method, errors, exceptions);

    for param in &method.arguments {
        let mut param_name = param.name.clone();
        escape_kw(&mut param_name); // Converts type to type_. Will think field
                                    // is missing otherwise.

        // Try to find both parameters
        let maybe_ron_param = find_ron_param_by_name(&param_name, ron_method);
        let maybe_ron_sibling_param = find_ron_param_by_name(&param_name, ron_sibling_method);

        match (maybe_ron_param.clone(), maybe_ron_sibling_param.clone()) {
            (Some(ron_param), Some(ron_sibling_param)) => check_ron_siblings_field(
                ron_method,
                ron_sibling_method,
                &ron_param,
                &ron_sibling_param,
                param,
                errors,
                exceptions,
            ),
            (Some(ron_param), None) => check_ron_siblings_only_one_field(
                &ron_param,
                ron_method.names.0.clone(),
                ron_sibling_method.names.0.clone(),
                param,
                errors,
                exceptions,
            ),
            (None, Some(ron_sibling_param)) => check_ron_siblings_only_one_field(
                &ron_sibling_param,
                ron_sibling_method.names.0.clone(),
                ron_method.names.0.clone(),
                param,
                errors,
                exceptions,
            ),
            (None, None) => {
                if !exceptions.is_method_field_exception(method.name.clone(), param_name) {
                    errors.push(ApiCheckError::ParamDoesNotExist {
                        method: method.name.clone(),
                        param: param.name.clone(),
                    });
                }
            }
        }
    }
}

fn check_ron_siblings_field(
    ron_method: &schema::Method,
    ron_sibling_method: &schema::Method,
    ron_param: &schema::Param,
    ron_sibling_param: &schema::Param,
    param: &Argument,
    errors: &mut Vec<ApiCheckError>,
    exceptions: &Exceptions,
) {
    // Sibling parameters must match exactly, down to the docs
    if ron_param != ron_sibling_param {
        errors.push(ApiCheckError::SiblingParamsDontMatch {
            method: ron_method.names.0.clone(),
            sibling: ron_sibling_method.names.0.clone(),
            param: param.name.clone(),
        });
    } else {
        check_param(ron_param, param, ron_method.names.0.clone(), false, errors, exceptions);
    }
}

// This function will add an error if the field is not an exception. Will check
// normally otherwise.
fn check_ron_siblings_only_one_field(
    ron_param: &schema::Param,
    ron_method_name: String,
    ron_method_without_param_name: String,
    param: &Argument,
    errors: &mut Vec<ApiCheckError>,
    exceptions: &Exceptions,
) {
    let mut param_name = param.name.clone();
    escape_kw(&mut param_name);

    // Some fields are common to have siblings. For example, message_id and
    // inline_message_id.
    if (!exceptions.is_sibling_param_exception(param_name.clone()))
        && (!exceptions
            .is_method_field_exception(ron_method_without_param_name.clone(), param_name))
    {
        errors.push(ApiCheckError::ParamDoesNotExist {
            method: ron_method_without_param_name,
            param: param.name.clone(),
        });
    } else {
        // It is in some exceptions. We don't care about optional fields, since
        // its an exception.
        check_param(ron_param, param, ron_method_name, true, errors, exceptions);
    }
}

fn check_ron_params(
    ron_method: &schema::Method,
    method: &ApiMethod,
    errors: &mut Vec<ApiCheckError>,
    usually_siblings: &UsuallySiblings,
    exceptions: &Exceptions,
) {
    let all_params: Vec<&String> = ron_method.params.iter().map(|a| &a.name).collect();
    for (param1, param2) in &usually_siblings.params {
        if all_params.contains(&param1) && all_params.contains(&param2) {
            if let Some(ron_param1) = find_ron_param_by_name(param1, ron_method) {
                if let Some(ron_param2) = find_ron_param_by_name(param2, ron_method) {
                    // If they arent optional then its like chat_id and user_id
                    // in getChatMember
                    if let schema::Type::Option(_) = ron_param1.ty {
                        if let schema::Type::Option(_) = ron_param2.ty {
                            errors.push(ApiCheckError::ParamsShouldBeSiblings {
                                method: ron_method.names.0.clone(),
                                param1: param1.to_owned(),
                                param2: param2.to_owned(),
                            })
                        }
                    }
                }
            } // No need to error if they dont exist, it is checked next
        }
    }

    for param in &method.arguments {
        let mut param_name = param.name.clone();
        escape_kw(&mut param_name);

        if let Some(ron_param) = find_ron_param_by_name(&param_name, ron_method) {
            check_param(&ron_param, param, method.name.clone(), false, errors, exceptions);
        } else if !exceptions.is_method_field_exception(method.name.clone(), param_name) {
            errors.push(ApiCheckError::ParamDoesNotExist {
                method: ron_method.names.0.clone(),
                param: param.name.clone(),
            });
        }
    }
}

// Because webarchive links like https://web.archive.org/web/20250817052931/https://core.telegram.org/bots/api should work too
fn extract_original_url(s: &str) -> &str {
    s.find("https://core.telegram.org")
        .map(|idx| &s[idx..])
        .expect("Documentation link doesnt have https://core.telegram.org")
}

// Checks everything about the method that is not params
fn check_ron_method_meta(
    ron_method: &schema::Method,
    method: &ApiMethod,
    errors: &mut Vec<ApiCheckError>,
    exceptions: &Exceptions,
) {
    check_type(
        &ron_method.return_ty,
        &method.return_type.0,
        "return_ty".to_owned(),
        method.name.clone(),
        errors,
        exceptions,
    );

    // Some docs are for some reason like api/#something, not api#something.
    if ron_method.tg_doc.replace("/#", "#")
        != extract_original_url(&method.documentation_link.replace("/#", "#"))
    {
        errors.push(ApiCheckError::MethodDocLinkDoesNotMatch {
            method: ron_method.names.0.clone(),
            doc_link: ron_method.tg_doc.clone(),
            actual_doc_link: method.documentation_link.clone(),
        });
    }
}

fn check_ron_method(
    ron_method: &schema::Method,
    method: &ApiMethod,
    errors: &mut Vec<ApiCheckError>,
    usually_siblings: &UsuallySiblings,
    exceptions: &Exceptions,
) {
    check_ron_method_meta(ron_method, method, errors, exceptions);
    check_ron_params(ron_method, method, errors, usually_siblings, exceptions);
}

fn check_param(
    ron_param: &schema::Param,
    param: &Argument,
    method_name: String,
    // If it is a method with a sibling, some optional fields could be required
    // in our schema
    ignore_optional: bool,
    errors: &mut Vec<ApiCheckError>,
    exceptions: &Exceptions,
) {
    let mut ron_param = ron_param.clone();

    if let schema::Type::Option(ron_param_type) = &ron_param.ty {
        if param.required {
            errors.push(ApiCheckError::ParamIsNotOptional {
                method: method_name.clone(),
                param: param.name.clone(),
            });
        }
        ron_param.ty = *ron_param_type.clone()
    } else if !param.required
        && !ignore_optional
        && !exceptions.is_requiredness_exception(method_name.clone(), param.name.clone())
    {
        errors.push(ApiCheckError::ParamIsNotRequired {
            method: method_name.clone(),
            param: param.name.clone(),
        });
    }

    check_type(
        &ron_param.ty,
        &param.kind.0,
        param.name.clone(),
        method_name.clone(),
        errors,
        exceptions,
    );
}

fn check_type(
    ron_type: &schema::Type,
    api_type: &Kind,
    param_name: String,
    method_name: String,
    errors: &mut Vec<ApiCheckError>,
    exceptions: &Exceptions,
) {
    // Assumes that the ron_type is not Option, since api_type has `required`
    // field instead
    assert!(!matches!(ron_type, &schema::Type::Option(_)), "ron_type can't be Option");

    // If it matches, do nothing
    match (ron_type, api_type) {
        (schema::Type::bool, Kind::Bool { default: _ }) => {}
        (
            schema::Type::u8
            | schema::Type::u16
            | schema::Type::u32
            | schema::Type::u64
            | schema::Type::i32
            | schema::Type::i64
            | schema::Type::DateTime, // DateTime is always an int timestamp in the TBA
            Kind::Integer { default: _, min, max, enumeration: _ },
        ) => {
            let (ron_min, ron_max) = match ron_type {
                schema::Type::u8 => (u8::MIN as i64, u8::MAX as i64),
                schema::Type::u16 => (u16::MIN as i64, u16::MAX as i64),
                schema::Type::u32 => (u32::MIN as i64, u32::MAX as i64),
                schema::Type::u64 => (u64::MIN as i64, i64::MAX), // u64::MAX will
                // overflow. And the TBA will never return something bigger than
                // i64.
                schema::Type::i32 => (i32::MIN as i64, i32::MAX as i64),
                schema::Type::i64 => (i64::MIN, i64::MAX),
                schema::Type::DateTime => (i64::MIN, i64::MAX),
                _ => unreachable!("Other types are not in the match statement"),
            };

            if min.is_some() && ron_min > min.unwrap() {
                errors.push(ApiCheckError::ParamIsTooRestrictive {
                    method: method_name.clone(),
                    param: param_name.clone(),
                    param_limit: ron_min,
                    actual_limit: min.unwrap(),
                })
            }
            if max.is_some() && ron_max < max.unwrap() {
                errors.push(ApiCheckError::ParamIsTooRestrictive {
                    method: method_name.clone(),
                    param: param_name.clone(),
                    param_limit: ron_max,
                    actual_limit: max.unwrap(),
                })
            }
        }
        (
            schema::Type::String | schema::Type::Url,
            Kind::String { default: _, min_len: _, max_len: _, enumeration: _ },
        ) => {}
        (schema::Type::f64, Kind::Float) => {}
        (schema::Type::True, Kind::Bool { default: Some(true) }) => {}
        (schema::Type::ArrayOf(ron_type), Kind::Array { array: api_type }) => {
            check_type(ron_type, &api_type.0, param_name, method_name, errors, exceptions);
        }
        (schema::Type::RawTy(ron_raw_type), Kind::Reference { reference: raw_type }) => {
            if ron_raw_type != raw_type
                && !exceptions.is_field_type_exception(ron_raw_type.to_owned(), raw_type.to_owned())
            {
                errors.push(ApiCheckError::ParamRawTyDoesNotMatch {
                    method: method_name.clone(),
                    param: param_name.clone(),
                    raw_type: ron_raw_type.to_owned(),
                    actual_type: raw_type.to_owned(),
                })
            }
        }
        (schema::Type::RawTy(_), Kind::AnyOf { any_of: _ }) => {} // If it's AnyOf, we have to
        // have our own type like `Recipient`
        (schema::Type::True, Kind::AnyOf { any_of: _ }) => {} // Or with AnyOf there could be
        // either `True` or `Message`, like with `editMessageMedia`
        (schema::Type::RawTy(_), _) => {} // Any other is fine, we can't check if
        // our type like `PollId` is actually String or Integer
        _ => errors.push(ApiCheckError::ParamTyDoesNotMatch {
            method: method_name.clone(),
            param: param_name.clone(),
            raw_type: ron_type.clone(),
            actual_type: api_type.clone(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_ron_schema() {
        let ron_schema = schema::get();
        let api_schema = get_api_schema();
        let mut errors = vec![];

        // Here you can set exceptions for fields that don't exist in our schema
        // for some reason
        let mut exceptions = Exceptions::new(vec![
            // Legacy combined checking schema field, replaced by
            // link_preview_options.
            Exception::MethodField {
                method: "editMessageText".to_owned(),
                param: "disable_web_page_preview".to_owned(),
            },
            // getGameHighScores has `target` field for that
            Exception::MethodField {
                method: "getGameHighScores".to_owned(),
                param: "chat_id".to_owned(),
            },
            Exception::MethodField {
                method: "getGameHighScores".to_owned(),
                param: "message_id".to_owned(),
            },
            Exception::MethodField {
                method: "getGameHighScores".to_owned(),
                param: "inline_message_id".to_owned(),
            },
            Exception::Requiredness {
                method: "editMessageText".to_owned(),
                param: "text".to_owned(),
            },
        ]);

        // Synthetic teloxide methods with no documented HTML source:
        // sibling *Inline splits of edit*/setGameScore/stopMessageLiveLocation
        // plus aliases. Emitted from ron-overrides.json synthetic_methods.
        for synthetic in [
            "editMessageCaptionInline",
            "editMessageLiveLocationInline",
            "editMessageMediaInline",
            "editMessageReplyMarkupInline",
            "editMessageTextInline",
            "editMessageWidgetDataInline",
            "getChatMembersCount",
            "kickChatMember",
            "sendGiftChat",
            "setGameScoreInline",
            "stopMessageLiveLocationInline",
        ] {
            exceptions.extend(vec![Exception::SyntheticMethod { method: synthetic.to_owned() }]);
        }

        // Some types can be more narrow in teloxide, e.g. `Me` is a subset of
        // `User`
        exceptions.extend(vec![
            Exception::FieldType {
                ron_raw_type: "ReplyMarkup".to_owned(),
                actual_type: "InlineKeyboardMarkup".to_owned(),
            },
            Exception::FieldType { ron_raw_type: "Me".to_owned(), actual_type: "User".to_owned() },
        ]);

        // If checker finds that one sibling has that field name, while the
        // other doesn't, it will consider it normal. To add a one-time
        // exception, refer to `missing_field_exceptions` argument.
        exceptions.extend(vec![
            Exception::SiblingParam { param: "inline_message_id".to_owned() },
            Exception::SiblingParam { param: "user_id".to_owned() },
            Exception::SiblingParam { param: "chat_id".to_owned() },
            Exception::SiblingParam { param: "message_id".to_owned() },
        ]);

        // Some params are usually siblings, and if they are not, its an error.
        let usually_siblings = UsuallySiblings::new(vec![
            ("inline_message_id".to_owned(), "message_id".to_owned()),
            ("user_id".to_owned(), "chat_id".to_owned()),
        ]);

        let api_version = format!("{}.{}", api_schema.version.major, api_schema.version.minor);
        let ron_version = ron_schema.api_version.ver.clone();
        if api_version != ron_version {
            panic!(
                "generated schema is of api version {ron_version}, while the checking schema is \
                 {api_version}. Please update the checking schema."
            );
        }

        let checked_methods: HashSet<_> =
            api_schema.methods.iter().map(|method| method.name.as_str()).collect();
        for method in &ron_schema.methods {
            if !checked_methods.contains(method.names.0.as_str())
                && !exceptions.is_synthetic_method_exception(method.names.0.clone())
            {
                errors.push(ApiCheckError::MethodIsNotChecked { method: method.names.0.clone() });
            }
        }

        for method in api_schema.methods {
            if let Some(ron_method) = find_ron_method_by_name(&method.name, &ron_schema) {
                if let Some(ref sibling) = ron_method.sibling {
                    let ron_sibling_method = find_ron_method_by_name(sibling, &ron_schema)
                        .unwrap_or_else(|| {
                            panic!(
                                "{}",
                                format!("Sibling method of {} does not exist", &method.name)
                            )
                        });

                    if ron_sibling_method.sibling != Some(ron_method.names.0.clone()) {
                        errors.push(ApiCheckError::SiblingsDontMatch {
                            method: ron_method.names.0.clone(),
                            fake_sibling: ron_sibling_method.names.0.clone(),
                        });
                        // No point in checking corrupt method
                        continue;
                    }

                    check_ron_siblings(
                        &ron_method,
                        &ron_sibling_method,
                        &method,
                        &mut errors,
                        &exceptions,
                    );
                } else {
                    check_ron_method(
                        &ron_method,
                        &method,
                        &mut errors,
                        &usually_siblings,
                        &exceptions,
                    );
                }
            } else {
                errors.push(ApiCheckError::MethodDoesNotExist { method: method.name });
            };
        }

        if !errors.is_empty() {
            let mut errors_string = String::new();
            for (i, error) in errors.iter().enumerate() {
                errors_string = format!("{errors_string}\n\n{}. {error}", i + 1);
            }
            panic!(
                "generated schema does not match the check schema. The errors \
                 are:\n\n{errors_string}",
            );
        }
    }
    // ---- Mutation fixtures for historical schema-gate blind spots (#250) ----
    //
    // These construct schema/API pairs in memory (independent of the
    // checked-in schema files) and assert that the intended check
    // fails — or, where the current IR/tooling deliberately or
    // accidentally does not represent the constraint, pin that gap
    // explicitly so fixing it flips the pin.

    fn ron_param(ty: schema::Type) -> schema::Param {
        schema::Param {
            name: "p".to_owned(),
            ty,
            descr: schema::Doc { md: String::new(), md_links: Default::default() },
        }
    }

    fn api_arg(required: bool, kind: Kind) -> Argument {
        Argument {
            name: "p".to_owned(),
            description: String::new(),
            required,
            kind: KindWrapper(kind),
        }
    }

    fn int_kind(min: Option<i64>, max: Option<i64>) -> Kind {
        Kind::Integer { default: None, min, max, enumeration: vec![] }
    }

    fn check_fixture(ron_ty: schema::Type, api_kind: Kind) -> Vec<ApiCheckError> {
        let mut errors = vec![];
        check_type(
            &ron_ty,
            &api_kind,
            "p".to_owned(),
            "m".to_owned(),
            &mut errors,
            &Exceptions::new(vec![]),
        );
        errors
    }

    #[test]
    fn integer_narrowing_that_cannot_represent_documented_range_fails() {
        // u8 in schema.ron cannot represent an API integer documented
        // up to 300 (cf. #236-style widening): the gate must reject.
        let errors = check_fixture(schema::Type::u8, int_kind(None, Some(300)));
        assert!(matches!(
            errors.as_slice(),
            [ApiCheckError::ParamIsTooRestrictive { param_limit: 255, actual_limit: 300, .. }]
        ));
        let errors = check_fixture(schema::Type::u8, int_kind(Some(-1), None));
        assert!(matches!(
            errors.as_slice(),
            [ApiCheckError::ParamIsTooRestrictive { param_limit: 0, actual_limit: -1, .. }]
        ));
        // i64 covers the documented range: no error.
        assert!(check_fixture(schema::Type::i64, int_kind(Some(-5), Some(5000))).is_empty());
        // u32 cannot represent the full i64 range either.
        let errors = check_fixture(schema::Type::u32, int_kind(None, Some(i64::MAX)));
        assert!(matches!(
            errors.as_slice(),
            [ApiCheckError::ParamIsTooRestrictive {
                param_limit: 4294967295,
                actual_limit: i64::MAX,
                ..
            }]
        ));
    }

    #[test]
    fn bool_requiredness_mismatch_fails() {
        let check = |ron_ty: schema::Type, required: bool, default: Option<bool>| {
            let mut errors = vec![];
            check_param(
                &ron_param(ron_ty),
                &api_arg(required, Kind::Bool { default }),
                "m".to_owned(),
                false,
                &mut errors,
                &Exceptions::new(vec![]),
            );
            errors
        };
        let optional_bool = || schema::Type::Option(Box::new(schema::Type::bool));
        let errors = check(optional_bool(), true, None);
        assert!(matches!(errors.as_slice(), [ApiCheckError::ParamIsNotOptional { .. }]));
        for default in [None, Some(false), Some(true)] {
            let errors = check(schema::Type::bool, false, default);
            assert!(matches!(errors.as_slice(), [ApiCheckError::ParamIsNotRequired { .. }]));
            assert!(check(optional_bool(), false, default).is_empty());
        }
        assert!(check(schema::Type::bool, true, None).is_empty());
    }

    #[test]
    fn true_literal_does_not_match_unrestricted_bool() {
        // ron `True` against an unrestricted Boolean must fail; against
        // Bool{default: Some(true)} (the literal-true wire shape) it passes.
        let errors = check_fixture(schema::Type::True, Kind::Bool { default: None });
        assert!(matches!(errors.as_slice(), [ApiCheckError::ParamTyDoesNotMatch { .. }]));
        let errors = check_fixture(schema::Type::True, Kind::Bool { default: Some(false) });
        assert!(matches!(errors.as_slice(), [ApiCheckError::ParamTyDoesNotMatch { .. }]));
        assert!(check_fixture(schema::Type::True, Kind::Bool { default: Some(true) }).is_empty());
        // Deliberate widening exception: ron `bool` against the
        // literal-true API shape is accepted (bool also admits false at
        // runtime; schema derivation alone cannot distinguish). Pinned
        // so tightening this later is a conscious change.
        assert!(check_fixture(schema::Type::bool, Kind::Bool { default: Some(true) }).is_empty());
    }

    #[test]
    fn true_wire_contract_distinguishes_literal_and_bool() {
        use crate::types::True;

        assert_eq!(serde_json::from_str::<True>("true").unwrap(), True);
        assert_eq!(serde_json::to_string(&True).unwrap(), "true");
        assert!(serde_json::from_str::<True>("false").is_err());
        assert!(!serde_json::from_str::<bool>("false").unwrap());
    }

    #[test]
    fn string_enumeration_loss_is_currently_unrepresentable_pin() {
        // KNOWN GAP (#250 item 4): `schema::Type` has no enum
        // representation, so losing a documented string enumeration
        // alternative cannot be detected by ron_check today. This pin
        // asserts current behavior; adding enum representation to the
        // IR must flip it to an error assertion.
        let errors = check_fixture(
            schema::Type::String,
            Kind::String {
                default: None,
                min_len: None,
                max_len: None,
                enumeration: vec!["a".to_owned(), "b".to_owned()],
            },
        );
        assert!(errors.is_empty(), "gap pin: string enumeration is not compared: {errors:?}");
    }

    #[test]
    fn union_arms_are_deliberate_exceptions() {
        // ron RawTy types (e.g. Recipient) intentionally stand in for
        // API AnyOf unions, and ron True stands in for True-or-Message
        // unions (editMessageMedia-style): both are accepted by design.
        let any_of = Kind::AnyOf {
            any_of: vec![
                KindWrapper(Kind::Integer {
                    default: None,
                    min: None,
                    max: None,
                    enumeration: vec![],
                }),
                KindWrapper(Kind::String {
                    default: None,
                    min_len: None,
                    max_len: None,
                    enumeration: vec![],
                }),
            ],
        };
        assert!(
            check_fixture(schema::Type::RawTy("Recipient".to_owned()), any_of.clone()).is_empty()
        );
        let true_or_message = Kind::AnyOf {
            any_of: vec![
                KindWrapper(Kind::Bool { default: Some(true) }),
                KindWrapper(Kind::Reference { reference: "Message".to_owned() }),
            ],
        };
        assert!(check_fixture(schema::Type::True, true_or_message).is_empty());
    }
}
