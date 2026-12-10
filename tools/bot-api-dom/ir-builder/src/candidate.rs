//! Candidate `schema.ron` generation from DOM IR + the committed
//! override table (`ron-overrides.json`, extracted from the current
//! hand-written RON and `patch.rs`). Everything the HTML cannot
//! express (teloxide newtypes/widths, patch_ty, siblings, validation
//! hooks, categories, multipart lists) is data in that file, cited
//! per section; everything else is derived from the IR.
//!
//! The structural diff against the current RON is pinned in
//! `ron-candidate-drift.json`: only documented residual categories
//! may remain (docs link rendering, sibling *Inline methods that the
//! DOM does not declare, multipart derivation details).

use crate::mirror::dom_wire;
use crate::Diagnostic;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Serialize, Deserialize, Clone)]
#[allow(dead_code)]
pub struct Schema {
    pub api_version: ApiVersion,
    pub methods: Vec<Method>,
    pub tg_categories: BTreeMap<String, String>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
#[allow(dead_code)]
pub struct ApiVersion {
    pub ver: String,
    pub date: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[allow(dead_code)]
pub struct Method {
    pub names: (String, String, String),
    pub return_ty: Type,
    pub doc: Doc,
    pub tg_doc: String,
    pub tg_category: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Doc>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub multipart: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validation: Option<String>,
    pub params: Vec<Param>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sibling: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
#[allow(dead_code)]
pub struct Doc {
    pub md: String,
    #[serde(default)]
    pub md_links: BTreeMap<String, String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[allow(dead_code)]
pub struct Param {
    pub name: String,
    pub ty: Type,
    pub descr: Doc,
}

#[allow(non_camel_case_types, dead_code)]
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub enum Type {
    True,
    u8,
    u16,
    u32,
    i32,
    u64,
    i64,
    f64,
    bool,
    String,
    Option(Box<Type>),
    ArrayOf(Box<Type>),
    RawTy(String),
    Url,
    DateTime,
}

// ---------- RON type expression parser (override table values) ----------

fn parse_type_expr(input: &str) -> Result<Type, String> {
    let mut chars = input.trim().chars().peekable();
    let ty = parse_type_inner(&mut chars)?;
    if chars.any(|c| !c.is_whitespace()) {
        return Err(format!("trailing characters in type expr {input:?}"));
    }
    Ok(ty)
}

fn parse_type_inner(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Result<Type, String> {
    let mut name = String::new();
    while let Some(&c) = chars.peek() {
        if c.is_alphanumeric() || c == '_' {
            name.push(chars.next().unwrap());
        } else {
            break;
        }
    }
    match name.as_str() {
        "Option" | "ArrayOf" => {
            expect(chars, '(')?;
            let inner = parse_type_inner(chars)?;
            expect(chars, ')')?;
            Ok(if name == "Option" {
                Type::Option(Box::new(inner))
            } else {
                Type::ArrayOf(Box::new(inner))
            })
        }
        "RawTy" => {
            expect(chars, '(')?;
            expect(chars, '"')?;
            let mut s = String::new();
            while let Some(c) = chars.next() {
                if c == '"' {
                    break;
                }
                s.push(c);
            }
            expect(chars, ')')?;
            Ok(Type::RawTy(s))
        }
        "True" => Ok(Type::True),
        "u8" => Ok(Type::u8),
        "u16" => Ok(Type::u16),
        "u32" => Ok(Type::u32),
        "i32" => Ok(Type::i32),
        "u64" => Ok(Type::u64),
        "i64" => Ok(Type::i64),
        "f64" => Ok(Type::f64),
        "bool" => Ok(Type::bool),
        "String" => Ok(Type::String),
        "Url" => Ok(Type::Url),
        "DateTime" => Ok(Type::DateTime),
        other => Err(format!("unknown RON type {other:?}")),
    }
}

fn expect(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, want: char) -> Result<(), String> {
    match chars.next() {
        Some(c) if c == want => Ok(()),
        other => Err(format!("expected {want:?}, found {other:?}")),
    }
}

// ---------- DOM -> RON base mapping ----------

fn dom_base(ty: &Value) -> Type {
    match ty.get("kind").and_then(Value::as_str) {
        Some("integer") => Type::i64,
        Some("string") => Type::String,
        Some("float") => Type::f64,
        Some("bool") => {
            if ty.get("const") == Some(&Value::Bool(true)) {
                Type::True
            } else {
                Type::bool
            }
        }
        Some("reference") => Type::RawTy(ty["name"].as_str().unwrap_or("?").to_string()),
        Some("array") => Type::ArrayOf(Box::new(dom_base(&ty["items"]))),
        // Unions need an override (Recipient/ReplyMarkup/UserId…);
        // without one, fall back to the first alternative and let the
        // pinned diff surface it.
        Some("or") => {
            ty["items"].as_array().and_then(|a| a.first()).map(dom_base).unwrap_or(Type::String)
        }
        _ => Type::String,
    }
}

/// Rebuild RON doc form from provider plain text + link targets:
/// occurrences of link texts become `[text]`, targets absolutized
/// against the Bot API docs URL (fragment hrefs), keyed by link text.
fn doc_from(description: &str, links: &Value) -> Doc {
    let mut md_links = BTreeMap::new();
    let mut md = description.to_string();
    let mut cursor = 0usize;
    if let Some(items) = links.as_array() {
        for link in items {
            let text = link["text"].as_str().unwrap_or("");
            let href = link["href"].as_str().unwrap_or("");
            if text.is_empty() {
                continue;
            }
            let absolute = if let Some(fragment) = href.strip_prefix('#') {
                format!("https://core.telegram.org/bots/api#{fragment}")
            } else {
                href.to_string()
            };
            md_links.entry(text.to_string()).or_insert(absolute);
            if md.contains(&format!("[{text}]")) {
                continue;
            }
            if let Some(pos) = md[cursor..].find(text) {
                let start = cursor + pos;
                let wrapped = format!("[{text}]");
                md.replace_range(start..start + text.len(), &wrapped);
                cursor = start + wrapped.len();
            }
        }
    }
    Doc { md, md_links }
}

fn to_pascal(camel: &str) -> String {
    let mut out = String::new();
    for (i, c) in camel.chars().enumerate() {
        if i == 0 {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn to_snake(camel: &str) -> String {
    let mut out = String::new();
    for (i, c) in camel.chars().enumerate() {
        if c.is_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn is_multipart_param(arg: &Value) -> bool {
    // Provider rules already encode the attach:// prose heuristic.
    if let Some(rules) = arg["type"].get("rules").and_then(Value::as_array) {
        if rules.iter().any(|r| r.as_str().is_some_and(|s| s.contains("MultipartReference"))) {
            return true;
        }
    }
    fn mentions_file(ty: &Value) -> bool {
        match ty.get("kind").and_then(Value::as_str) {
            Some("reference") => ty["name"]
                .as_str()
                .is_some_and(|n| n.starts_with("Input") && n != "InputPollOption"),
            Some("or") => {
                ty["items"].as_array().is_some_and(|items| items.iter().any(mentions_file))
            }
            Some("array") => mentions_file(&ty["items"]),
            _ => false,
        }
    }
    mentions_file(&arg["type"])
}

/// Generate candidate methods from IR + overrides.
pub fn generate(ir: &Value, overrides: &Value) -> Result<Schema, Diagnostic> {
    let err =
        |msg: String| Diagnostic { code: "E_CANDIDATE_GEN", path: String::new(), message: msg };
    let ov_methods = overrides["methods"].as_object().cloned().unwrap_or_default();
    let patch_ty = overrides["patch_ty"].as_array().cloned().unwrap_or_default();

    let mut methods = Vec::new();
    for method in ir["methods"].as_array().cloned().unwrap_or_default() {
        let name = method["name"].as_str().unwrap_or("?").to_string();
        let ov = ov_methods.get(&name).cloned().unwrap_or(Value::Null);

        let mut return_ty = ov
            .get("return_ty")
            .and_then(Value::as_str)
            .map(parse_type_expr)
            .transpose()
            .map_err(|e| err(e))?
            .unwrap_or_else(|| dom_base(&method["return_type"]));

        // patch_ty return-side: none today (params only), kept general.
        let _ = &mut return_ty;

        let mut params = Vec::new();
        for arg in method["args"].as_array().cloned().unwrap_or_default() {
            let pname = arg["name"].as_str().unwrap_or("?").to_string();
            let required = arg["required"] == Value::Bool(true);
            let mut ty = ov["param_ty"]
                .get(&pname)
                .and_then(Value::as_str)
                .map(parse_type_expr)
                .transpose()
                .map_err(|e| err(e))?;
            if ty.is_none() {
                // patch_ty applies before explicit overrides in the
                // legacy pipeline; overrides already reflect it, this
                // is for params without an override entry.
                let patched = patch_ty.iter().find(|p| {
                    p["method"].as_str() == Some(name.as_str())
                        && p["param"].as_str() == Some(pname.as_str())
                });
                ty = patched
                    .and_then(|p| p["to"].as_str())
                    .map(parse_type_expr)
                    .transpose()
                    .map_err(|e| err(e))?;
            }
            let ty = ty.unwrap_or_else(|| {
                let base = dom_base(&arg["type"]);
                if required {
                    base
                } else {
                    Type::Option(Box::new(base))
                }
            });
            params.push(Param {
                name: pname,
                ty,
                descr: doc_from(
                    arg["description"].as_str().unwrap_or(""),
                    &arg["links"],
                ),
            });
        }

        let multipart: Vec<String> = if let Some(list) = ov["multipart"].as_array() {
            list.iter().filter_map(Value::as_str).map(str::to_string).collect()
        } else {
            method["args"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .filter(|a| is_multipart_param(a))
                .map(|a| a["name"].as_str().unwrap_or("?").to_string())
                .collect()
        };

        methods.push(Method {
            names: (name.clone(), to_pascal(&name), to_snake(&name)),
            return_ty,
            doc: doc_from(
                method["description"].as_str().unwrap_or(""),
                &method["links"],
            ),
            tg_doc: ov["tg_doc"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| method["docs_link"].as_str().unwrap_or("").to_string()),
            tg_category: ov["tg_category"].as_str().unwrap_or("").to_string(),
            notes: Vec::new(),
            multipart,
            validation: ov["validation"].as_str().map(str::to_string),
            params,
            sibling: ov["sibling"].as_str().map(str::to_string),
        });
    }

    let tg_categories: BTreeMap<String, String> = overrides["tg_categories"]
        .as_object()
        .map(|m| {
            m.iter().filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string()))).collect()
        })
        .unwrap_or_default();
    let api_version = ApiVersion {
        ver: overrides["api_version"]["ver"].as_str().unwrap_or("10.5").to_string(),
        date: overrides["api_version"]["date"].as_str().unwrap_or("").to_string(),
    };

    Ok(Schema { api_version, methods, tg_categories })
}

pub fn load_schema_file(path: &Path) -> Result<Schema, Diagnostic> {
    let text = std::fs::read_to_string(path).map_err(|e| Diagnostic {
        code: "E_RON_READ",
        path: path.display().to_string(),
        message: e.to_string(),
    })?;
    ron::from_str(&text).map_err(|e| Diagnostic {
        code: "E_RON_PARSE",
        path: path.display().to_string(),
        message: e.to_string(),
    })
}

fn type_label(ty: &Type) -> String {
    match ty {
        Type::True => "True".into(),
        Type::u8 => "u8".into(),
        Type::u16 => "u16".into(),
        Type::u32 => "u32".into(),
        Type::i32 => "i32".into(),
        Type::u64 => "u64".into(),
        Type::i64 => "i64".into(),
        Type::f64 => "f64".into(),
        Type::bool => "bool".into(),
        Type::String => "String".into(),
        Type::Option(i) => format!("Option({})", type_label(i)),
        Type::ArrayOf(i) => format!("ArrayOf({})", type_label(i)),
        Type::RawTy(s) => format!("RawTy({s})"),
        Type::Url => "Url".into(),
        Type::DateTime => "DateTime".into(),
    }
}

/// Structural diff candidate vs current RON, categorized entries.
pub fn candidate_diff(candidate: &Schema, current: &Schema) -> BTreeSet<String> {
    let mut drift = BTreeSet::new();
    if candidate.api_version != current.api_version {
        drift.insert(format!(
            "api-version: candidate {:?} != current {:?}",
            candidate.api_version, current.api_version
        ));
    }
    if candidate.tg_categories != current.tg_categories {
        drift.insert("tg-categories: mismatch".to_string());
    }
    let cur: BTreeMap<&str, &Method> =
        current.methods.iter().map(|m| (m.names.0.as_str(), m)).collect();
    let cand: BTreeMap<&str, &Method> =
        candidate.methods.iter().map(|m| (m.names.0.as_str(), m)).collect();
    for name in cand.keys() {
        if !cur.contains_key(name) {
            drift.insert(format!("method-only-in-candidate: {name}"));
        }
    }
    for name in cur.keys() {
        if !cand.contains_key(name) {
            drift.insert(format!("method-only-in-current: {name}"));
        }
    }
    for (name, cm) in &cand {
        let Some(um) = cur.get(name) else { continue };
        if cm.names != um.names {
            drift.insert(format!(
                "{name}: names candidate {:?} != current {:?}",
                cm.names, um.names
            ));
        }
        if cm.return_ty != um.return_ty {
            drift.insert(format!(
                "{name}<return>: candidate {} != current {}",
                type_label(&cm.return_ty),
                type_label(&um.return_ty)
            ));
        }
        if cm.tg_doc != um.tg_doc {
            drift.insert(format!("{name}: tg_doc mismatch"));
        }
        if cm.tg_category != um.tg_category {
            drift.insert(format!("{name}: tg_category mismatch"));
        }
        if cm.validation != um.validation {
            drift.insert(format!("{name}: validation mismatch"));
        }
        if cm.sibling != um.sibling {
            drift.insert(format!("{name}: sibling mismatch"));
        }
        let mut cmp = cm.multipart.clone();
        cmp.sort();
        let mut ump = um.multipart.clone();
        ump.sort();
        if cmp != ump {
            drift.insert(format!("{name}: multipart candidate {cmp:?} != current {ump:?}"));
        }
        if cm.doc.md != um.doc.md {
            drift.insert(format!("{name}: doc-md mismatch"));
        }
        if cm.doc.md_links != um.doc.md_links {
            drift.insert(format!("{name}: doc-links mismatch"));
        }
        if cm.notes.len() != um.notes.len() {
            drift.insert(format!(
                "{name}: notes candidate {} != current {}",
                cm.notes.len(),
                um.notes.len()
            ));
        }
        let uparams: BTreeMap<&str, &Param> =
            um.params.iter().map(|p| (p.name.as_str(), p)).collect();
        for cp in &cm.params {
            match uparams.get(cp.name.as_str()) {
                None => {
                    drift.insert(format!("{} {}: param only in candidate", name, cp.name));
                }
                Some(up) => {
                    if cp.ty != up.ty {
                        drift.insert(format!(
                            "{}.{}: ty candidate {} != current {}",
                            name,
                            cp.name,
                            type_label(&cp.ty),
                            type_label(&up.ty)
                        ));
                    }
                    if cp.descr.md != up.descr.md {
                        drift.insert(format!("{}.{}: doc-md mismatch", name, cp.name));
                    }
                    if cp.descr.md_links != up.descr.md_links {
                        drift.insert(format!("{}.{}: doc-links mismatch", name, cp.name));
                    }
                }
            }
        }
        for up in &um.params {
            if !cm.params.iter().any(|p| p.name == up.name) {
                drift.insert(format!("{}.{}: param only in current", name, up.name));
            }
        }
    }
    drift
}

/// Compare a candidate diff against the pinned residual set.
pub fn check_candidate_diff(
    candidate_path: &Path,
    root: &Path,
    tool_dir: &Path,
) -> Vec<Diagnostic> {
    let candidate = match load_schema_file(candidate_path) {
        Ok(s) => s,
        Err(d) => return vec![d],
    };
    let current = match load_schema_file(&root.join("crates/teloxide-core/schema.ron")) {
        Ok(s) => s,
        Err(d) => return vec![d],
    };
    let actual = candidate_diff(&candidate, &current);
    let pin_path = tool_dir.join("ron-candidate-drift.json");
    let pin_text = match std::fs::read_to_string(&pin_path) {
        Ok(t) => t,
        Err(e) => {
            return vec![Diagnostic {
                code: "E_DRIFT_PIN_READ",
                path: pin_path.display().to_string(),
                message: e.to_string(),
            }]
        }
    };
    let pinned: BTreeSet<String> =
        serde_json::from_str::<Vec<String>>(&pin_text).unwrap_or_default().into_iter().collect();
    let mut errors = Vec::new();
    for d in actual.difference(&pinned).take(10) {
        errors.push(Diagnostic {
            code: "E_CANDIDATE_DRIFT_NEW",
            path: "ron-candidate".into(),
            message: format!("new candidate drift: {d}"),
        });
    }
    for d in pinned.difference(&actual).take(10) {
        errors.push(Diagnostic {
            code: "E_CANDIDATE_DRIFT_RESOLVED",
            path: "ron-candidate".into(),
            message: format!("resolved candidate drift (update pin): {d}"),
        });
    }
    errors
}

pub fn emit_candidate_drift_pin(
    candidate_path: &Path,
    root: &Path,
    tool_dir: &Path,
) -> Result<(), Diagnostic> {
    let candidate = load_schema_file(candidate_path)?;
    let current = load_schema_file(&root.join("crates/teloxide-core/schema.ron"))?;
    let drift = candidate_diff(&candidate, &current);
    let values: Vec<Value> = drift.iter().map(|s| Value::String(s.clone())).collect();
    let text = serde_json::to_string_pretty(&Value::Array(values)).unwrap() + "\n";
    std::fs::write(tool_dir.join("ron-candidate-drift.json"), text).map_err(|e| Diagnostic {
        code: "E_DRIFT_PIN_WRITE",
        path: "ron-candidate-drift.json".into(),
        message: e.to_string(),
    })
}

pub fn overrides_from(tool_dir: &Path) -> Result<Value, Diagnostic> {
    let path = tool_dir.join("ron-overrides.json");
    let text = std::fs::read_to_string(&path).map_err(|e| Diagnostic {
        code: "E_OVERRIDES_READ",
        path: path.display().to_string(),
        message: e.to_string(),
    })?;
    serde_json::from_str(&text).map_err(|e| Diagnostic {
        code: "E_OVERRIDES_PARSE",
        path: path.display().to_string(),
        message: e.to_string(),
    })
}

#[allow(dead_code)]
fn wire_of(ty: &Value) -> String {
    dom_wire(ty)
}
