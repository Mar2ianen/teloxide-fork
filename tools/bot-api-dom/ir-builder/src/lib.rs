//! Neutral IR over the pinned DOM provider (`tba-parser`).
//!
//! The DOM provider keeps a documented `True` type cell distinct from a
//! prose default. Letting them collide is a hard error, never a guess.

//! The IR is provider-neutral JSON: no Teloxide type names, no Rust shapes.
//! Provider-derived prose heuristics (`field_rules`) are carried as named
//! rules with their provenance, not silently promoted to requirements.

pub mod mirror;
mod reviewed_field_literals;
mod reviewed_integer_ranges;

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use tba_parser::{semantics::field_rules, Argument, Field, MethodArgs, ObjectData, Parsed, Type};

/// SHA-256 of the unpacked frozen Bot API 10.5 HTML
/// (`docs/bot-api-10.5/source.json` in teloxide-fork).
pub const PINNED_HTML_SHA256: &str =
    "2d8be93c21e827d3c9fba747a31f50ed83587a452ede07172f6a25321552bcb1";

/// tba-schema branch/commit carrying the pinned provider snapshot.
pub const PROVIDER_REF: &str =
    "Mar2ianen/tba-schema research/dom-provider-10-5@be70b7bcd4503dec8718676035e8ffa4743954d2";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: &'static str,
    pub path: String,
    pub message: String,
}

impl Diagnostic {
    fn new(code: &'static str, path: impl Into<String>, message: impl Into<String>) -> Self {
        Self { code, path: path.into(), message: message.into() }
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex(&hasher.finalize())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// A plain IR default applies to every omission. Scoped defaults are kept
// in the original description until the IR can express their conditions.
fn documented_bool_default(description: &str) -> (Option<bool>, bool) {
    let lower = description.to_ascii_lowercase();
    let mut unconditional = None;
    let mut scoped = false;
    for (value, phrase) in [(true, "defaults to true"), (false, "defaults to false")] {
        for (start, _) in lower.match_indices(phrase) {
            let tail = &lower[start + phrase.len()..];
            if tail.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let qualifier = tail.strip_prefix(char::is_whitespace).map(str::trim_start);
            match qualifier.and_then(|tail| tail.strip_prefix("for ")) {
                Some(scope)
                    if !scope.is_empty()
                        && !scope.starts_with("example")
                        && !scope.starts_with("instance") =>
                {
                    scoped = true;
                }
                _ => unconditional = unconditional.or(Some(value)),
            }
        }
    }
    (unconditional, scoped)
}

fn type_ir(ty: &Type, description: &str, top_level: bool) -> Result<Value, Diagnostic> {
    match ty {
        Type::Integer { default, min, max, one_of } => Ok(json!({
            "kind": "integer",
            "default": default,
            "min": min,
            "max": max,
            "one_of": one_of,
        })),
        Type::String { default, min_len, max_len, one_of } => Ok(json!({
            "kind": "string",
            "default": default,
            "min_len": min_len,
            "max_len": max_len,
            "one_of": one_of,
        })),
        Type::Bool { const_value, default } => {
            // Recover trailing prose defaults missed by the sentence parser,
            // but never apply the surrounding field prose to nested leaves.
            let (prose_default, scoped) =
                if top_level { documented_bool_default(description) } else { (None, false) };
            // The provider can also infer the first qualified value as an
            // ordinary default. Neither inference applies to every omission.
            let (provider_default, prose_default) =
                if scoped { (None, None) } else { (*default, prose_default) };
            if const_value.is_some() && scoped
                || matches!((provider_default, prose_default), (Some(a), Some(b)) if a != b)
            {
                return Err(Diagnostic::new("E_BOOL_AMBIGUOUS", "", "conflicting bool defaults"));
            }
            match (*const_value, provider_default.or(prose_default)) {
                (Some(true), None) => Ok(json!({"kind":"bool", "const":true})),
                (Some(false), None) => Err(Diagnostic::new(
                    "E_BOOL_CONST_VALUE",
                    "",
                    "only True type cells are supported",
                )),
                (Some(_), Some(_)) => Err(Diagnostic::new(
                    "E_BOOL_AMBIGUOUS",
                    "",
                    "bool literal cannot have a prose default",
                )),
                (None, Some(value)) => Ok(json!({"kind":"bool", "default":value})),
                (None, None) => Ok(json!({"kind":"bool"})),
            }
        }
        Type::Float => Ok(json!({"kind": "float"})),
        Type::Or(types) => {
            let items = types
                .iter()
                .map(|t| type_ir(t, description, false))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(json!({"kind": "or", "items": items}))
        }
        Type::Array(inner) => Ok(json!({
            "kind": "array",
            "items": type_ir(inner, description, false)?,
        })),
        Type::Object(name) => Ok(json!({"kind": "reference", "name": name})),
    }
}

fn links_ir(links: &[(String, String)]) -> Value {
    Value::Array(links.iter().map(|(text, href)| json!({"text": text, "href": href})).collect())
}

/// Correct the provider's legacy use of string defaults for fixed literals.
/// Presence is carried separately; the literal must never fill a missing field.
fn is_documented_string_const(description: &str, value: &str) -> bool {
    let description = description.trim_end().trim_end_matches('.');
    [format!("“{value}”"), format!("\"{value}\""), value.to_string()]
        .iter()
        .filter_map(|token| description.strip_suffix(token))
        .any(|prefix| {
            ["always ", "must be "].iter().any(|phrase| {
                prefix.strip_suffix(phrase).is_some_and(|before| {
                    let before = before.trim_end();
                    before.is_empty()
                        || before.ends_with([',', '.', ';', ':'])
                        || before.ends_with("Currently,")
                })
            })
        })
}

fn field_ir(
    name: &str,
    kind: &Type,
    required: bool,
    description: &str,
    description_md: &str,
    links: &[(String, String)],
) -> Result<Value, Diagnostic> {
    let mut ty = type_ir(kind, description, true).map_err(|mut d| {
        if d.path.is_empty() {
            d.path = format!("/{name}");
        }
        d
    })?;
    if let Type::String { default: Some(value), .. } = kind {
        if is_documented_string_const(description, value) {
            ty["default"] = Value::Null;
            ty["const"] = json!(value);
        }
    }
    let rules: Vec<String> =
        field_rules(kind, description).iter().map(|r| format!("{r:?}")).collect();
    if let Value::Object(map) = &mut ty {
        map.insert("rules".into(), json!(rules));
    }
    Ok(json!({
        "name": name,
        "required": required,
        "links": links_ir(links),
        "description_md": description_md,
        "type": ty,
        "description": description,
    }))
}

fn retain_send_video_cover_multipart_reference(
    method: &str,
    name: &str,
    kind: &Type,
    description: &str,
    multipart: bool,
    field: &mut Value,
) {
    if (method, name) != ("sendVideo", "cover") || !multipart {
        return;
    }
    let Type::Or(items) = kind else { return };
    let is_input_file = |ty: &Type| matches!(ty, Type::Object(name) if name == "InputFile");
    let is_string = |ty: &Type| matches!(ty, Type::String { .. });
    let [first, second] = items.as_slice() else { return };
    if ((is_input_file(first) && is_string(second)) || (is_string(first) && is_input_file(second)))
        && description.contains("“attach://<file_attach_name>” to upload a new one")
        && description.contains("using multipart/form-data under <file_attach_name> name")
    {
        field["type"]["rules"]
            .as_array_mut()
            .expect("field_ir always supplies a type rules array")
            .push(json!("MultipartReference"));
    }
}

/// Build the neutral IR from a provider parse of the frozen HTML.
pub fn build_ir(parsed: &Parsed, html_sha256: &str) -> Result<Value, Diagnostic> {
    let mut objects = Vec::new();
    for object in &parsed.objects {
        let (kind, fields, elements) = match &object.data {
            ObjectData::Fields(fields) => {
                let mut out = Vec::new();
                for f in fields {
                    let mut field = field_ir(
                        &f.name,
                        &f.kind,
                        f.required,
                        &f.description,
                        &f.description_md,
                        &f.links,
                    )
                    .map_err(|mut d| {
                        d.path =
                            format!("/objects/{}/{}", object.name, d.path.trim_start_matches('/'));
                        d
                    })?;
                    reviewed_integer_ranges::apply_object(
                        &object.name,
                        &f.name,
                        &f.description,
                        &mut field,
                    )?;
                    if object.name == "InlineQuery" && f.name == "query" {
                        if let Some(max) = f
                            .description
                            .strip_prefix("Text of the query (up to ")
                            .and_then(|s| s.strip_suffix(" characters)"))
                            .and_then(|s| s.parse::<u64>().ok())
                        {
                            field["type"]["max_len"] = json!(max);
                        }
                    }
                    let open_domain = match (object.name.as_str(), f.name.as_str()) {
                        ("VideoQuality", "codec") => f
                            .description
                            .starts_with("Codec that was used to encode the video, for example, “"),
                        ("KeyboardButtonRequestManagedBot", "suggested_username") => {
                            f.description.starts_with(
                                "Optional. Suggested username for the bot. The username must end \
                                 with “",
                            )
                        }
                        _ => false,
                    };
                    if open_domain {
                        field["type"]["one_of"] = json!([]);
                    }
                    reviewed_field_literals::apply(
                        &object.name,
                        &f.name,
                        &f.description,
                        &mut field,
                    );
                    out.push(field);
                }
                ("fields", out, Vec::new())
            }
            ObjectData::Elements(items) => {
                let mut out = Vec::new();
                for item in items {
                    out.push(type_ir(item, "", false)?);
                }
                ("elements", Vec::new(), out)
            }
            ObjectData::Unknown => ("unknown", Vec::new(), Vec::new()),
        };
        objects.push(json!({
            "name": object.name,
            "kind": kind,
            "description": object.description,
            "description_md": object.description_md,
            "links": links_ir(&object.description_links),
            "docs_link": object.docs_link,
            "fields": fields,
            "elements": elements,
        }));
    }

    let mut methods = Vec::new();
    for method in &parsed.methods {
        let (multipart, args): (bool, &[Argument]) = match &method.args {
            MethodArgs::No => (false, &[]),
            MethodArgs::Yes(args) => (false, args),
            MethodArgs::WithMultipart(args) => (true, args),
        };
        let mut arg_values = Vec::new();
        for arg in args {
            let mut field = field_ir(
                &arg.name,
                &arg.kind,
                arg.required,
                &arg.description,
                &arg.description_md,
                &arg.links,
            )
            .map_err(|mut d| {
                d.path = format!("/methods/{}/{}", method.name, d.path.trim_start_matches('/'));
                d
            })?;
            reviewed_integer_ranges::apply(&method.name, &arg.name, &arg.description, &mut field)?;
            reviewed_field_literals::apply(&method.name, &arg.name, &arg.description, &mut field);
            retain_send_video_cover_multipart_reference(
                &method.name,
                &arg.name,
                &arg.kind,
                &arg.description,
                multipart,
                &mut field,
            );
            arg_values.push(field);
        }
        let return_type =
            type_ir(&method.return_type, &method.description, true).map_err(|mut d| {
                if d.path.is_empty() {
                    d.path = format!("/methods/{}/return_type", method.name);
                }
                d
            })?;
        methods.push(json!({
            "name": method.name,
            "description": method.description,
            "description_md": method.description_md,
            "links": links_ir(&method.description_links),
            "docs_link": method.docs_link,
            "return_type": return_type,
            "multipart": multipart,
            "args": arg_values,
        }));
    }

    Ok(json!({
        "format": "tba-dom-ir/1",
        "source": {
            "html_sha256": html_sha256,
            "provider_ref": PROVIDER_REF,
            "api_version": parsed.version.to_string(),
            "recent_changes": {
                // NaiveDate Display is ISO YYYY-MM-DD; Datelike is not
                // re-exported by the provider, so parse the string.
                "year": parsed.recent_changes.to_string()[0..4].parse::<i64>().unwrap_or(0),
                "month": parsed.recent_changes.to_string()[5..7].parse::<i64>().unwrap_or(0),
                "day": parsed.recent_changes.to_string()[8..10].parse::<i64>().unwrap_or(0),
            },
        },
        "counts": {
            "objects": parsed.objects.len(),
            "methods": parsed.methods.len(),
        },
        "objects": objects,
        "methods": methods,
    }))
}

/// Parse HTML with the pinned provider and build the IR.
pub fn ir_from_html(html: &str) -> Result<Value, Diagnostic> {
    let parsed = tba_parser::get(html)
        .map_err(|e| Diagnostic::new("E_PROVIDER_PARSE", String::new(), e.to_string()))?;
    build_ir(&parsed, &sha256_hex(html.as_bytes()))
}

/// Deterministic serialization: sorted keys (serde_json default map),
/// two-space pretty printing, trailing newline.
pub fn ir_to_bytes(ir: &Value) -> Vec<u8> {
    let mut text = serde_json::to_string_pretty(ir).expect("IR serializes");
    text.push('\n');
    text.into_bytes()
}

fn collect_refs(ty: &Value, path: &str, out: &mut Vec<(String, String)>) {
    if let Value::Object(map) = ty {
        match map.get("kind").and_then(Value::as_str) {
            Some("reference") => {
                if let Some(name) = map.get("name").and_then(Value::as_str) {
                    out.push((path.to_string(), name.to_string()));
                }
            }
            Some("or") => {
                if let Some(items) = map.get("items").and_then(Value::as_array) {
                    for (i, item) in items.iter().enumerate() {
                        collect_refs(item, &format!("{path}/items/{i}"), out);
                    }
                }
            }
            Some("array") => {
                if let Some(items) = map.get("items") {
                    collect_refs(items, &format!("{path}/items"), out);
                }
            }
            _ => {}
        }
    }
}

/// The schema does not record a length unit. Match the pinned backend's
/// conservative check: reject only if no supported counting unit fits.
fn string_len_definitely_outside(s: &str, min_len: Option<u64>, max_len: Option<u64>) -> bool {
    [s.chars().count(), s.encode_utf16().count(), s.len()]
        .into_iter()
        .map(|n| n as u64)
        .all(|n| min_len.is_some_and(|lo| n < lo) || max_len.is_some_and(|hi| n > hi))
}

fn check_type_node(ty: &Value, path: &str, errors: &mut Vec<Diagnostic>) {
    let Value::Object(map) = ty else { return };
    let has_const = map.get("const").is_some_and(|v| !v.is_null());
    let has_default = map.get("default").is_some_and(|v| !v.is_null());
    if map.get("kind").and_then(Value::as_str) == Some("bool") {
        if has_default && !map["default"].is_boolean() {
            errors.push(Diagnostic::new(
                "E_BOOL_DEFAULT_VALUE",
                path,
                "bool default must be true or false",
            ));
        }
        if has_const && has_default {
            errors.push(Diagnostic::new(
                "E_BOOL_AMBIGUOUS",
                path,
                "bool node carries both const and default",
            ));
        }
        if has_const && map.get("const") != Some(&Value::Bool(true)) {
            errors.push(Diagnostic::new(
                "E_BOOL_CONST_VALUE",
                path,
                "only const:true is produced by the True type cell",
            ));
        }
    }
    if map.get("kind").and_then(Value::as_str) == Some("integer") {
        // These slots mirror the provider's Option<i64> and Vec<i64>.
        for (field, code) in [
            ("default", "E_INTEGER_DEFAULT_VALUE"),
            ("min", "E_INTEGER_BOUND_VALUE"),
            ("max", "E_INTEGER_BOUND_VALUE"),
        ] {
            if map.get(field).is_some_and(|v| !v.is_null() && v.as_i64().is_none()) {
                errors.push(Diagnostic::new(
                    code,
                    path,
                    format!("integer {field} must be a signed 64-bit integer"),
                ));
            }
        }
        if map.get("one_of").is_some_and(|values| {
            !values.as_array().is_some_and(|items| items.iter().all(|v| v.as_i64().is_some()))
        }) {
            errors.push(Diagnostic::new(
                "E_INTEGER_ENUM_VALUE",
                path,
                "integer one_of must be an array of signed 64-bit integers",
            ));
        }
        let min = map.get("min").and_then(Value::as_i64);
        let max = map.get("max").and_then(Value::as_i64);
        if matches!((min, max), (Some(lo), Some(hi)) if lo > hi) {
            errors.push(Diagnostic::new(
                "E_RANGE_INVERTED",
                path,
                "integer minimum exceeds maximum",
            ));
        }
        let outside = |n| min.is_some_and(|lo| n < lo) || max.is_some_and(|hi| n > hi);
        let choices = map.get("one_of").and_then(Value::as_array);
        if let Some(choices) = choices {
            for n in choices.iter().filter_map(Value::as_i64).filter(|&n| outside(n)) {
                errors.push(Diagnostic::new(
                    "E_ENUM_OUT_OF_RANGE",
                    path,
                    format!("enumeration value {n} is outside the integer range"),
                ));
            }
        }
        let int_const = map.get("const").and_then(Value::as_i64);
        if has_const && int_const.is_none() {
            errors.push(Diagnostic::new(
                "E_INTEGER_CONST_VALUE",
                path,
                "integer const must be a signed 64-bit integer",
            ));
        }
        if has_const && has_default {
            errors.push(Diagnostic::new(
                "E_INTEGER_CONST_AND_DEFAULT",
                path,
                "integer node carries both const and default",
            ));
        }
        for (field, value, range_code, enum_code) in [
            ("const", int_const, "E_INTEGER_CONST_OUT_OF_RANGE", "E_INTEGER_CONST_NOT_IN_ENUM"),
            (
                "default",
                map.get("default").and_then(Value::as_i64),
                "E_INTEGER_DEFAULT_OUT_OF_RANGE",
                "E_INTEGER_DEFAULT_NOT_IN_ENUM",
            ),
        ] {
            if let Some(n) = value {
                if outside(n) {
                    errors.push(Diagnostic::new(
                        range_code,
                        path,
                        format!("integer {field} {n} is outside the integer range"),
                    ));
                }
                if choices.is_some_and(|choices| {
                    !choices.is_empty() && !choices.iter().any(|v| v.as_i64() == Some(n))
                }) {
                    errors.push(Diagnostic::new(
                        enum_code,
                        path,
                        format!("integer {field} {n} is not in the nonempty one_of set"),
                    ));
                }
            }
        }
    }
    if map.get("kind").and_then(Value::as_str) == Some("string") {
        if has_const && has_default {
            errors.push(Diagnostic::new(
                "E_STRING_CONST_AND_DEFAULT",
                path,
                "string node carries both const and default",
            ));
        }
        if has_const && !map.get("const").is_some_and(Value::is_string) {
            errors.push(Diagnostic::new(
                "E_STRING_CONST_VALUE",
                path,
                "string const must be a string",
            ));
        }

        if has_default && !map.get("default").is_some_and(Value::is_string) {
            errors.push(Diagnostic::new(
                "E_STRING_DEFAULT_VALUE",
                path,
                "string default must be a string",
            ));
        }

        let choices = map
            .get("one_of")
            .and_then(Value::as_array)
            .filter(|items| items.iter().all(Value::is_string));
        if map.contains_key("one_of") && choices.is_none() {
            errors.push(Diagnostic::new(
                "E_STRING_ENUM_VALUE",
                path,
                "string one_of must be an array of strings",
            ));
        }
        if let Some(choices) = choices.filter(|choices| !choices.is_empty()) {
            for (slot, code) in [
                ("const", "E_STRING_CONST_NOT_IN_ENUM"),
                ("default", "E_STRING_DEFAULT_NOT_IN_ENUM"),
            ] {
                if let Some(text) = map.get(slot).and_then(Value::as_str) {
                    if !choices.iter().any(|value| value.as_str() == Some(text)) {
                        errors.push(Diagnostic::new(
                            code,
                            path,
                            format!("string {slot} {text:?} is not in the nonempty one_of set"),
                        ));
                    }
                }
            }
        }

        // Parsed length bounds lack a counting unit. Validate their shape and
        // consistency, but do not assume Unicode scalars, UTF-16, or UTF-8 bytes.
        for key in ["min_len", "max_len"] {
            if map.get(key).is_some_and(|value| !value.is_null() && value.as_u64().is_none()) {
                errors.push(Diagnostic::new(
                    "E_STRING_LENGTH_BOUND",
                    path,
                    format!("string {key} must be a nonnegative integer"),
                ));
            }
        }
        let min_len = map.get("min_len").and_then(Value::as_u64);
        let max_len = map.get("max_len").and_then(Value::as_u64);
        if let (Some(min_len), Some(max_len)) = (min_len, max_len) {
            if min_len > max_len {
                errors.push(Diagnostic::new(
                    "E_RANGE_INVERTED",
                    path,
                    format!("string min_len {min_len} exceeds max_len {max_len}"),
                ));
            }
        }
        let check_length = |value: &Value, code, label: &str, errors: &mut Vec<Diagnostic>| {
            if let Some(text) = value.as_str() {
                if string_len_definitely_outside(text, min_len, max_len) {
                    errors.push(Diagnostic::new(
                        code,
                        path,
                        format!("string {label} {text:?} cannot fit the length bounds"),
                    ));
                }
            }
        };
        if !matches!((min_len, max_len), (Some(lo), Some(hi)) if lo > hi) {
            for (key, code) in [
                ("const", "E_STRING_CONST_OUT_OF_RANGE"),
                ("default", "E_STRING_DEFAULT_OUT_OF_RANGE"),
            ] {
                if let Some(value) = map.get(key) {
                    check_length(value, code, key, errors);
                }
            }
            if let Some(choices) = map.get("one_of").and_then(Value::as_array) {
                for value in choices {
                    check_length(value, "E_STRING_ENUM_OUT_OF_RANGE", "one_of entry", errors);
                }
            }
        }
    }
    if let Some(rules) = map.get("rules").and_then(Value::as_array) {
        for rule in rules.iter().filter_map(Value::as_str) {
            let name = rule.split_ascii_whitespace().next();
            let outer_bounds_ok = match name {
                Some("ArrayLength") => rule
                    .strip_prefix("ArrayLength { min: ")
                    .and_then(|bounds| bounds.strip_suffix(" }"))
                    .and_then(|bounds| bounds.split_once(", max: "))
                    .and_then(|(min, max)| {
                        Some((min.parse::<u64>().ok()?, max.parse::<u64>().ok()?))
                    })
                    .map(|(min, max)| min <= max),
                Some("ArrayMaxLength") => rule
                    .strip_prefix("ArrayMaxLength { max: ")
                    .and_then(|max| max.strip_suffix(" }"))
                    .and_then(|max| max.parse::<u64>().ok())
                    .map(|_| true),
                _ => None,
            };
            if matches!(name, Some("ArrayLength" | "ArrayMaxLength"))
                && (outer_bounds_ok != Some(true)
                    || map.get("kind").and_then(Value::as_str) != Some("array"))
            {
                errors.push(Diagnostic::new(
                    "E_ARRAY_CARDINALITY",
                    path,
                    "an outer array rule requires an array and ordered nonnegative bounds",
                ));
            }
            if rule.starts_with("ArrayItemsMaxLength") {
                let max = rule
                    .strip_prefix("ArrayItemsMaxLength { max: ")
                    .and_then(|max| max.strip_suffix(" }"))
                    .and_then(|max| max.parse::<usize>().ok());
                if max.is_none()
                    || map.get("kind").and_then(Value::as_str) != Some("array")
                    || ty["items"]["kind"].as_str() != Some("array")
                {
                    errors.push(Diagnostic::new(
                        "E_ARRAY_ITEMS_MAX_LENGTH",
                        path,
                        "ArrayItemsMaxLength requires a nonnegative bound and an array of arrays",
                    ));
                }
            }
        }
    }
    for key in ["items"] {
        match map.get(key) {
            Some(Value::Array(items)) => {
                for (i, item) in items.iter().enumerate() {
                    check_type_node(item, &format!("{path}/{key}/{i}"), errors);
                }
            }
            Some(inner) => check_type_node(inner, &format!("{path}/{key}"), errors),
            None => {}
        }
    }
}

fn check_fields(fields: &Value, path: &str, errors: &mut Vec<Diagnostic>) {
    let Some(fields) = fields.as_array() else { return };
    let mut seen = BTreeSet::new();
    for (i, field) in fields.iter().enumerate() {
        let name = field.get("name").and_then(Value::as_str).unwrap_or("?");
        if !seen.insert(name.to_string()) {
            errors.push(Diagnostic::new(
                "E_DUPLICATE_NAME",
                format!("{path}/{i}"),
                format!("duplicate field {name}"),
            ));
        }
        if let Some(ty) = field.get("type") {
            check_type_node(ty, &format!("{path}/{i}/type"), errors);
        }
    }
}

/// Structural semantic validation. Returns (errors, warnings).
pub fn validate_ir(ir: &Value) -> (Vec<Diagnostic>, Vec<Diagnostic>) {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    let objects = ir.get("objects").and_then(Value::as_array);
    let methods = ir.get("methods").and_then(Value::as_array);
    let (Some(objects), Some(methods)) = (objects, methods) else {
        errors.push(Diagnostic::new(
            "E_IR_SHAPE",
            String::new(),
            "IR must carry objects and methods arrays",
        ));
        return (errors, warnings);
    };

    let mut object_names = BTreeSet::new();
    for (i, object) in objects.iter().enumerate() {
        let name = object.get("name").and_then(Value::as_str).unwrap_or("?");
        if !object_names.insert(name.to_string()) {
            errors.push(Diagnostic::new(
                "E_DUPLICATE_NAME",
                format!("/objects/{i}"),
                format!("duplicate object {name}"),
            ));
        }
        if object.get("kind").and_then(Value::as_str) == Some("unknown") {
            warnings.push(Diagnostic::new(
                "W_UNSUPPORTED_FORM",
                format!("/objects/{i}"),
                format!("object {name} has no documented field table or element list"),
            ));
        }
        check_fields(
            object.get("fields").unwrap_or(&Value::Null),
            &format!("/objects/{i}/fields"),
            &mut errors,
        );
        if let Some(elements) = object.get("elements").and_then(Value::as_array) {
            for (j, el) in elements.iter().enumerate() {
                check_type_node(el, &format!("/objects/{i}/elements/{j}"), &mut errors);
            }
        }
    }

    let mut method_names = BTreeSet::new();
    for (i, method) in methods.iter().enumerate() {
        let name = method.get("name").and_then(Value::as_str).unwrap_or("?");
        if !method_names.insert(name.to_string()) {
            errors.push(Diagnostic::new(
                "E_DUPLICATE_NAME",
                format!("/methods/{i}"),
                format!("duplicate method {name}"),
            ));
        }
        check_fields(
            method.get("args").unwrap_or(&Value::Null),
            &format!("/methods/{i}/args"),
            &mut errors,
        );
        if let Some(ret) = method.get("return_type") {
            check_type_node(ret, &format!("/methods/{i}/return_type"), &mut errors);
        }
    }

    // Reference resolution over the whole IR.
    let mut refs = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        if let Some(fields) = object.get("fields").and_then(Value::as_array) {
            for (j, field) in fields.iter().enumerate() {
                if let Some(ty) = field.get("type") {
                    collect_refs(ty, &format!("/objects/{i}/fields/{j}/type"), &mut refs);
                }
            }
        }
        if let Some(elements) = object.get("elements").and_then(Value::as_array) {
            for (j, el) in elements.iter().enumerate() {
                collect_refs(el, &format!("/objects/{i}/elements/{j}"), &mut refs);
            }
        }
    }
    for (i, method) in methods.iter().enumerate() {
        if let Some(ret) = method.get("return_type") {
            collect_refs(ret, &format!("/methods/{i}/return_type"), &mut refs);
        }
        if let Some(args) = method.get("args").and_then(Value::as_array) {
            for (j, arg) in args.iter().enumerate() {
                if let Some(ty) = arg.get("type") {
                    collect_refs(ty, &format!("/methods/{i}/args/{j}/type"), &mut refs);
                }
            }
        }
    }
    for (path, name) in refs {
        if !object_names.contains(&name) {
            errors.push(Diagnostic::new(
                "E_UNRESOLVED_REFERENCE",
                path,
                format!("reference to undefined object {name}"),
            ));
        }
    }

    (errors, warnings)
}

fn first_diff(actual: &Value, expected: &Value, path: &str) -> Option<Diagnostic> {
    match (actual, expected) {
        (Value::Object(a), Value::Object(e)) => {
            let mut keys: Vec<&String> = a.keys().chain(e.keys()).collect();
            keys.sort();
            keys.dedup();
            for key in keys {
                let child = format!("{path}/{key}");
                match (a.get(key), e.get(key)) {
                    (Some(av), Some(ev)) => {
                        if let Some(d) = first_diff(av, ev, &child) {
                            return Some(d);
                        }
                    }
                    (Some(_), None) => {
                        return Some(Diagnostic::new(
                            "E_IR_DRIFT",
                            child,
                            "key present in IR but not in golden",
                        ));
                    }
                    (None, Some(_)) => {
                        return Some(Diagnostic::new(
                            "E_IR_DRIFT",
                            child,
                            "key missing from IR (present in golden)",
                        ));
                    }
                    (None, None) => {}
                }
            }
            None
        }
        (Value::Array(a), Value::Array(e)) => {
            if a.len() != e.len() {
                return Some(Diagnostic::new(
                    "E_IR_DRIFT",
                    path,
                    format!("array length {} != golden {}", a.len(), e.len()),
                ));
            }
            for (i, (av, ev)) in a.iter().zip(e).enumerate() {
                if let Some(d) = first_diff(av, ev, &format!("{path}/{i}")) {
                    return Some(d);
                }
            }
            None
        }
        _ => {
            if actual != expected {
                Some(Diagnostic::new(
                    "E_IR_DRIFT",
                    path,
                    format!("value {actual} != golden {expected}"),
                ))
            } else {
                None
            }
        }
    }
}

/// Compare a built IR against the golden IR. Object/method order matters:
/// golden drift is a semantic event, not a formatting event.
pub fn diff_against_golden(actual: &Value, expected: &Value) -> Vec<Diagnostic> {
    first_diff(actual, expected, "").into_iter().collect()
}

fn find_named<'a>(list: &'a [Value], name: &str) -> Option<&'a Value> {
    list.iter().find(|v| v.get("name").and_then(Value::as_str) == Some(name))
}

/// Lowering spot-checks against real teloxide generated code. Scoped to
/// the getMe / setMySettings / BotFullInfo.is_bot slice; the known Rust
/// literal gap is pinned explicitly and any change to the set is an error.
pub fn lowering_checks(
    ir: &Value,
    teloxide_root: &std::path::Path,
) -> (Vec<Diagnostic>, Vec<Diagnostic>) {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let objects = ir.get("objects").and_then(Value::as_array).cloned().unwrap_or_default();
    let methods = ir.get("methods").and_then(Value::as_array).cloned().unwrap_or_default();

    let read =
        |rel: &str| -> Option<String> { std::fs::read_to_string(teloxide_root.join(rel)).ok() };

    // getMe -> BotFullInfo in the generated payload.
    match find_named(&methods, "getMe").and_then(|m| m.get("return_type")) {
        Some(Value::Object(map))
            if map.get("name").and_then(Value::as_str) == Some("BotFullInfo") => {}
        other => errors.push(Diagnostic::new(
            "E_LOWERING_GETME_RETURN",
            "/methods/getMe/return_type",
            format!("IR getMe return is {other:?}, expected reference BotFullInfo"),
        )),
    }
    match read("crates/teloxide-core/src/payloads/get_me.rs") {
        Some(text) if text.contains("=> BotFullInfo") => {}
        _ => errors.push(Diagnostic::new(
            "E_LOWERING_GETME_PAYLOAD",
            "crates/teloxide-core/src/payloads/get_me.rs",
            "generated GetMe payload does not return BotFullInfo",
        )),
    }

    // setMySettings -> literal True in the generated payload.
    match find_named(&methods, "setMySettings").and_then(|m| m.get("return_type")) {
        Some(Value::Object(map))
            if map.get("kind").and_then(Value::as_str) == Some("bool")
                && map.get("const") == Some(&Value::Bool(true)) => {}
        other => errors.push(Diagnostic::new(
            "E_LOWERING_SETMYSETTINGS_RETURN",
            "/methods/setMySettings/return_type",
            format!("IR setMySettings return is {other:?}, expected bool const:true"),
        )),
    }
    match read("crates/teloxide-core/src/payloads/set_my_settings.rs") {
        Some(text) if text.contains("=> True") => {}
        _ => errors.push(Diagnostic::new(
            "E_LOWERING_SETMYSETTINGS_PAYLOAD",
            "crates/teloxide-core/src/payloads/set_my_settings.rs",
            "generated SetMySettings payload does not return True",
        )),
    }

    // BotFullInfo.is_bot: IR says required const:true (via User flattening
    // in Rust). Current Rust is a plain bool — the #250 loss. Pinned as a
    // known gap; resolving it must update this list deliberately.
    let mut gaps: Vec<String> = Vec::new();
    let is_bot_const = find_named(&objects, "BotFullInfo")
        .and_then(|o| o.get("fields"))
        .and_then(Value::as_array)
        .and_then(|fields| find_named(fields, "is_bot"))
        .and_then(|f| f.get("type"))
        .and_then(|t| t.get("const"))
        == Some(&Value::Bool(true));
    if is_bot_const {
        let user_rs = read("crates/teloxide-core/src/types/user.rs").unwrap_or_default();
        if user_rs.contains("pub is_bot: bool") {
            gaps.push("BotFullInfo.is_bot".to_string());
        }
    }
    let pinned: Vec<&str> = vec!["BotFullInfo.is_bot"];
    if gaps.iter().map(String::as_str).collect::<Vec<_>>() != pinned {
        errors.push(Diagnostic::new(
            "E_RUST_GAP_SET_CHANGED",
            "crates/teloxide-core/src/types/user.rs",
            format!("Rust literal gaps {gaps:?} != pinned {pinned:?}; update the pin deliberately"),
        ));
    } else {
        for gap in &gaps {
            warnings.push(Diagnostic::new(
                "W_RUST_LITERAL_GAP",
                String::new(),
                format!(
                    "{gap}: IR constrains the field to literal true, Rust accepts any bool (known \
                     #250 debt)"
                ),
            ));
        }
    }

    (errors, warnings)
}

/// Strip prose descriptions for metamorphic comparisons where the
/// transformation is defined on text content, not on semantics.
pub fn strip_descriptions(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                if k != "description" && k != "description_md" && k != "docs_link" {
                    out.insert(k.clone(), strip_descriptions(v));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(strip_descriptions).collect()),
        other => other.clone(),
    }
}

/// Convenience for tests: parse + build without the pinned-hash gate.
pub fn ir_from_html_unchecked(html: &str) -> Result<Value, Diagnostic> {
    ir_from_html(html)
}

// Re-exported field/argument shapes kept for API stability of callers.
pub type IrField = Field;
pub type IrArgument = Argument;
