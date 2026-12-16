//! DOM IR -> `Schema` lowering: the single implementation that turns
//! the canonical JSON IR (`bot_api_ir.json`, generated from the frozen
//! Bot API 10.5 HTML by the pinned DOM provider in
//! `tools/bot-api-dom/`) plus the teloxide override table
//! (`schema_overrides.json`, extracted from the former hand-written
//! schema and `patch.rs`) into the `Schema` the payload/requester
//! macros consume. Facts come from the IR; teloxide-specific choices
//! (newtypes, widths, patch_ty provenance, siblings, validation,
//! categories, multipart lists, synthetic methods) are data in the
//! overrides file, cited per section there.

use super::schema::{ApiVersion, Doc, Method, Param, Schema, Type};
use serde_json::Value;
use std::collections::BTreeMap;

const BOT_API_IR: &str = include_str!("bot_api_ir.json");
const SCHEMA_OVERRIDES: &str = include_str!("schema_overrides.json");

/// SHA-256 of the unpacked frozen Bot API 10.5 HTML
/// (`docs/bot-api-10.5/source.json`); the DOM lane CI verifies the IR
/// reproduces from exactly this input.
const PINNED_HTML_SHA256: &str = "2d8be93c21e827d3c9fba747a31f50ed83587a452ede07172f6a25321552bcb1";

fn doc2(md: String, links: BTreeMap<String, String>) -> Doc {
    Doc { md, md_links: links.into_iter().collect() }
}

pub fn build() -> Schema {
    let ir: Value = serde_json::from_str(BOT_API_IR).expect("embedded bot_api_ir.json parses");
    assert_eq!(
        ir.get("format").and_then(Value::as_str),
        Some("tba-dom-ir/1"),
        "unsupported BOT API IR format"
    );
    assert_eq!(
        ir["source"]["html_sha256"].as_str(),
        Some(PINNED_HTML_SHA256),
        "BOT API IR was not generated from the pinned 10.5 HTML"
    );
    let overrides: Value =
        serde_json::from_str(SCHEMA_OVERRIDES).expect("embedded schema_overrides.json parses");
    generate(&ir, &overrides).expect("DOM IR lowering to Schema")
}

fn decode_override_type(value: &Value) -> Result<Type, String> {
    serde_json::from_value(value.clone()).map_err(|error| error.to_string())
}

/// The old generator is kept as a migration cross-check. The album
/// union comes from the same documented IR, not a profile override.
fn album_parameter(ty: &Value, required: bool) -> Result<Type, String> {
    let members = [
        "InputMediaAudio",
        "InputMediaDocument",
        "InputMediaLivePhoto",
        "InputMediaPhoto",
        "InputMediaVideo",
    ];
    let items = ty["items"]["items"].as_array();
    if required
        && ty["kind"] == "array"
        && ty["items"]["kind"] == "or"
        && items.is_some_and(|items| {
            items.len() == members.len()
                && members.iter().all(|member| {
                    items.iter().any(|item| {
                        item["kind"] == "reference" && item["name"].as_str() == Some(member)
                    })
                })
        })
    {
        return Ok(Type::ArrayOf(Box::new(Type::RawTy("InputMediaGroupItem".to_owned()))));
    }
    Err("sendMediaGroup.media no longer has the documented five-member album type".to_owned())
}

// Compatibility path for the in-crate oracle. As in the new backend,
// these rules only select an idiomatic Rust name for an exact IR shape.
fn rust_argument_binding(parameter: &str, ty: &Value, required: bool) -> Option<Type> {
    let name = match (parameter, ty["kind"].as_str()) {
        ("chat_id" | "from_chat_id", Some("or"))
            if ty["items"].as_array().is_some_and(|members| {
                members.len() == 2
                    && members.iter().any(|member| member["kind"] == "integer")
                    && members.iter().any(|member| member["kind"] == "string")
            }) =>
        {
            "Recipient"
        }
        ("business_connection_id", Some("string")) => "BusinessConnectionId",
        ("message_effect_id", Some("string")) => "EffectId",
        (
            "parse_mode"
            | "custom_description_parse_mode"
            | "description_parse_mode"
            | "explanation_parse_mode"
            | "question_parse_mode"
            | "text_parse_mode",
            Some("string"),
        ) => "ParseMode",
        _ => return None,
    };
    let bound = Type::RawTy(name.to_owned());
    Some(if required { bound } else { Type::Option(Box::new(bound)) })
}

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
struct DocLinkContext {
    payloads: std::collections::BTreeSet<String>,
    types: std::collections::BTreeSet<String>,
    deny_types: std::collections::BTreeSet<String>,
    keep_keys: std::collections::BTreeSet<String>,
}

impl DocLinkContext {
    /// Mirrors patch.rs `intra_links` target resolution: links whose
    /// rewritten target does not exist are dropped (unwrapped) so
    /// rustdoc stays clean; external-URL links are kept as-is.
    fn target_exists(&self, text: &str) -> bool {
        if self.keep_keys.contains(text) {
            return true;
        }
        if text.contains(&['-', '_', '.', ' '][..]) || text == "games" {
            return true;
        }
        if text == "unbanned" {
            return self.payloads.contains("UnbanChatMember");
        }
        let first_lowercase = text.chars().next().is_some_and(char::is_lowercase);
        if first_lowercase && text != "update" {
            let mut pascal = text.to_string();
            if let Some(f) = pascal.get_mut(0..1) {
                f.make_ascii_uppercase();
            }
            self.payloads.contains(&pascal)
        } else {
            self.types.contains(text) && !self.deny_types.contains(text)
        }
    }
}

fn doc_from(description: &str, links: &Value, ctx: &DocLinkContext) -> Doc {
    let mut md_links = BTreeMap::new();
    let mut md = description.to_string();
    let mut cursor = 0usize;
    if let Some(items) = links.as_array() {
        for link in items {
            let text = link["text"].as_str().unwrap_or("");
            let href = link["href"].as_str().unwrap_or("");
            if text.is_empty() || !ctx.target_exists(text) {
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
    // Literal angle brackets from HTML text (e.g. <token>) must not be
    // parsed as HTML tags by rustdoc.
    let md = md.replace('<', "&lt;");
    doc2(md, md_links)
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
pub fn generate(ir: &Value, overrides: &Value) -> Result<Schema, String> {
    let ov_methods = overrides["methods"].as_object().cloned().unwrap_or_default();

    // Sibling params must match exactly, docs included (ron_check):
    // for params shared with a synthetic sibling, reuse its descr.
    let sibling_descr: std::collections::BTreeMap<String, BTreeMap<String, Doc>> = overrides
        ["synthetic_methods"]
        .as_object()
        .map(|synthetic| {
            synthetic
                .iter()
                .map(|(mname, spec)| {
                    let params = spec["params"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                        .iter()
                        .map(|p| {
                            (
                                p["name"].as_str().unwrap_or("?").to_string(),
                                doc2(
                                    p["descr"]["md"].as_str().unwrap_or("").to_string(),
                                    p["descr"]["md_links"]
                                        .as_object()
                                        .map(|m| {
                                            m.iter()
                                                .filter_map(|(k, v)| {
                                                    v.as_str().map(|s| (k.clone(), s.to_string()))
                                                })
                                                .collect()
                                        })
                                        .unwrap_or_default(),
                                ),
                            )
                        })
                        .collect();
                    (mname.clone(), params)
                })
                .collect()
        })
        .unwrap_or_default();

    let doc_ctx = {
        let mut payloads: std::collections::BTreeSet<String> = ir["methods"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| m["name"].as_str())
                    .map(|n| {
                        let mut pascal = n.to_string();
                        if let Some(f) = pascal.get_mut(0..1) {
                            f.make_ascii_uppercase();
                        }
                        pascal
                    })
                    .collect()
            })
            .unwrap_or_default();
        if let Some(synthetic) = overrides["synthetic_methods"].as_object() {
            for spec in synthetic.values() {
                if let Some(pascal) = spec["names"][1].as_str() {
                    payloads.insert(pascal.to_string());
                }
            }
        }
        let types: std::collections::BTreeSet<String> = ir["objects"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter(|o| o["kind"] == "fields")
                    .filter_map(|o| o["name"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let deny_types: std::collections::BTreeSet<String> = overrides["doc_link_deny_types"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        let keep_keys: std::collections::BTreeSet<String> = overrides["doc_patch_link_keys"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        DocLinkContext { payloads, types, deny_types, keep_keys }
    };

    let mut methods = Vec::new();
    for method in ir["methods"].as_array().cloned().unwrap_or_default() {
        let name = method["name"].as_str().unwrap_or("?").to_string();
        let ov = ov_methods.get(&name).cloned().unwrap_or(Value::Null);

        let return_ty = ov
            .get("return_ty")
            .map(decode_override_type)
            .transpose()?
            .unwrap_or_else(|| dom_base(&method["return_type"]));

        let dest_ov = overrides["destination_overrides"].get(&name).cloned().unwrap_or(Value::Null);
        let drop_params: std::collections::BTreeSet<String> = dest_ov["drop"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        let has_sibling = ov["sibling"].as_str().is_some();
        let mut params = Vec::new();
        for arg in method["args"].as_array().cloned().unwrap_or_default() {
            let pname = arg["name"].as_str().unwrap_or("?").to_string();
            // Sibling encoding: base methods carry the chat destination,
            // the synthetic *Inline sibling carries inline_message_id.
            if drop_params.contains(&pname) || (has_sibling && pname == "inline_message_id") {
                continue;
            }
            let required = arg["required"] == Value::Bool(true);
            let ty = ov["param_ty"].get(&pname).map(decode_override_type).transpose()?;
            // NOTE: patch_ty is intentionally NOT applied here. The
            // candidate file is pre-patch like the historical input;
            // codegen::schema::get applies patch_ty (patch.rs) at load
            // time. Applying it here would double-apply (Url/DateTime
            // assertion in patch_types). The patch_ty table stays in
            // schema_overrides.json as provenance for the 11 entries.
            let ty = if name == "sendMediaGroup" && pname == "media" {
                if ty.is_some() {
                    return Err("sendMediaGroup.media is derived from IR, not an override".into());
                }
                album_parameter(&arg["type"], required)?
            } else {
                ty.or_else(|| rust_argument_binding(&pname, &arg["type"], required)).unwrap_or_else(
                    || {
                        let base = dom_base(&arg["type"]);
                        if required {
                            base
                        } else {
                            Type::Option(Box::new(base))
                        }
                    },
                )
            };
            let descr = ov["sibling"]
                .as_str()
                .and_then(|sib| sibling_descr.get(sib))
                .and_then(|m| m.get(&pname))
                .cloned()
                .unwrap_or_else(|| {
                    doc_from(arg["description"].as_str().unwrap_or(""), &arg["links"], &doc_ctx)
                });
            params.push(Param { name: pname, ty, descr });
        }

        // Destination override additions (e.g. synthetic TargetMessage).
        if let Some(adds) = dest_ov["add"].as_array() {
            for add in adds {
                params.push(Param {
                    name: add["name"].as_str().unwrap_or("?").to_string(),
                    ty: decode_override_type(&add["ty"])?,
                    descr: Doc {
                        md: add["descr"]["md"].as_str().unwrap_or("").to_string(),
                        md_links: add["descr"]["md_links"]
                            .as_object()
                            .map(|m| {
                                m.iter()
                                    .filter_map(|(k, v)| {
                                        v.as_str().map(|s| (k.clone(), s.to_string()))
                                    })
                                    .collect()
                            })
                            .unwrap_or_default(),
                    },
                });
            }
        }

        // Multipart lists are explicit override data only: methods with
        // manual MultipartPayload impls (requests/multipart_payload.rs)
        // must stay [], or the macro-generated impl conflicts (E0119 in
        // scratch builds). Derivation from IR rules was measured and
        // rejected for exactly that reason.
        let multipart: Vec<String> = ov["multipart"]
            .as_array()
            .map(|list| list.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        let _ = is_multipart_param;

        methods.push(Method {
            names: (name.clone(), to_pascal(&name), to_snake(&name)),
            return_ty,
            doc: doc_from(method["description"].as_str().unwrap_or(""), &method["links"], &doc_ctx),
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

    // Synthetic teloxide-only methods (sibling Inline splits, aliases):
    // verbatim data from schema_overrides.json, no HTML source exists.
    if let Some(synthetic) = overrides["synthetic_methods"].as_object() {
        let mut names: Vec<&String> = synthetic.keys().collect();
        names.sort();
        for name in names {
            let spec = &synthetic[name];
            let tup = spec["names"].as_array().cloned().unwrap_or_default();
            let str_at = |i: usize| tup.get(i).and_then(Value::as_str).unwrap_or("").to_string();
            let doc_of = |v: &Value| Doc {
                md: v["md"].as_str().unwrap_or("").to_string(),
                md_links: v["md_links"]
                    .as_object()
                    .map(|m| {
                        m.iter()
                            .filter_map(|(k, val)| val.as_str().map(|s| (k.clone(), s.to_string())))
                            .collect()
                    })
                    .unwrap_or_default(),
            };
            let params = spec["params"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|p| {
                    Ok(Param {
                        name: p["name"].as_str().unwrap_or("?").to_string(),
                        ty: decode_override_type(&p["ty"])?,
                        descr: doc_of(&p["descr"]),
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            methods.push(Method {
                names: (str_at(0), str_at(1), str_at(2)),
                return_ty: decode_override_type(&spec["return_ty"])?,
                doc: doc_of(&spec["doc"]),
                tg_doc: spec["tg_doc"].as_str().unwrap_or("").to_string(),
                tg_category: spec["tg_category"].as_str().unwrap_or("").to_string(),
                notes: Vec::new(),
                multipart: spec["multipart"]
                    .as_array()
                    .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                    .unwrap_or_default(),
                validation: spec["validation"].as_str().map(str::to_string),
                params,
                sibling: spec["sibling"].as_str().map(str::to_string),
            });
        }
    }

    let tg_categories: indexmap::IndexMap<String, String> = overrides["tg_categories"]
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

#[test]
fn type_overrides_require_structured_json_for_non_scalar_types() {
    let literal = serde_json::json!({"Option": {"RawTy": "TargetMessage"}});
    assert_eq!(
        decode_override_type(&literal).unwrap(),
        Type::Option(Box::new(Type::RawTy("TargetMessage".into())))
    );
    let legacy = serde_json::json!(r#"Option(RawTy("TargetMessage"))"#);
    assert!(decode_override_type(&legacy).is_err());
    assert!(decode_override_type(&Value::Null).is_err());
}
