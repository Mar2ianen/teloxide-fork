//! Full-coverage comparisons of the DOM IR against the two legacy
//! inputs it would replace: `custom_v2.json` (test-time schema check)
//! and `schema.ron` (compile-time payload/requester generation).
//! Every divergence is pinned in a checked-in drift file; any change
//! to a drift set fails `check` until the pin is deliberately updated
//! with an explanation (see REPLACEMENT-READINESS.md).

use crate::Diagnostic;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

pub fn dom_wire(ty: &Value) -> String {
    match ty.get("kind").and_then(Value::as_str) {
        Some("integer") => "Integer".into(),
        Some("string") => "String".into(),
        Some("float") => "Float".into(),
        Some("bool") => {
            if ty.get("const") == Some(&Value::Bool(true)) {
                "True".into()
            } else {
                "Boolean".into()
            }
        }
        Some("reference") => {
            let name = ty["name"].as_str().unwrap_or("?");
            if name == "Recipient" {
                "Integer or String".into()
            } else {
                name.to_string()
            }
        }
        Some("array") => format!("Array of {}", dom_wire(&ty["items"])),
        Some("or") => ty["items"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(dom_wire)
                    .collect::<Vec<_>>()
                    .join(" or ")
            })
            .unwrap_or_default(),
        other => format!("{other:?}"),
    }
}

fn wire_set(wire: &str) -> Vec<String> {
    // Split on " or " / ", " / " and " like the Python audit does.
    let normalized = wire.replace(", ", " or ").replace(" and ", " or ");
    let mut parts: Vec<String> = normalized
        .split(" or ")
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    parts.sort();
    parts
}

fn mirror_wire(info: &Value) -> String {
    match info.get("type").and_then(Value::as_str) {
        Some("reference") => {
            let name = info["reference"].as_str().unwrap_or("?");
            if name == "Recipient" {
                "Integer or String".into()
            } else {
                name.to_string()
            }
        }
        Some("array") => format!("Array of {}", mirror_wire(&info["array"])),
        Some("any_of") => info["any_of"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(mirror_wire)
                    .collect::<Vec<_>>()
                    .join(" or ")
            })
            .unwrap_or_default(),
        Some("bool") => {
            if info.get("default") == Some(&Value::Bool(true)) {
                "True".into()
            } else {
                "Boolean".into()
            }
        }
        Some("integer") => "Integer".into(),
        Some("float") => "Float".into(),
        Some("string") => "String".into(),
        Some("object") => "Object".into(),
        Some("null") => "Null".into(),
        other => format!("{other:?}"),
    }
}

fn named<'a>(list: &'a [Value], name: &str) -> Option<&'a Value> {
    list.iter()
        .find(|v| v.get("name").and_then(Value::as_str) == Some(name))
}

fn sorted_drfit(set: &BTreeSet<String>) -> Vec<String> {
    set.iter().cloned().collect()
}

/// Object-field drift DOM IR vs custom_v2.json, in the exact string
/// format of docs/bot-api-10.5/legacy-object-field-debt.json
/// (audit.py `object_field_drift`).
pub fn object_mirror_drift(ir: &Value, mirror: &Value) -> BTreeSet<String> {
    let mut drift = BTreeSet::new();
    let mirror_objects = mirror["objects"].as_array().cloned().unwrap_or_default();
    for object in ir["objects"].as_array().cloned().unwrap_or_default() {
        if object["kind"] != "fields" {
            continue;
        }
        let name = object["name"].as_str().unwrap_or("?");
        let mirror_obj = named(&mirror_objects, name);
        let shape = mirror_obj
            .and_then(|o| o["type"].as_str())
            .unwrap_or("absent");
        if shape != "properties" {
            drift.insert(format!(
                "{name}: object field table represented as {shape}"
            ));
            continue;
        }
        let props = mirror_obj.unwrap()["properties"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        for field in object["fields"].as_array().cloned().unwrap_or_default() {
            let fname = field["name"].as_str().unwrap_or("?");
            let key = format!("{name}.{fname}");
            let expected = dom_wire(&field["type"]);
            match named(&props, fname) {
                None => {
                    let req = if field["required"] == Value::Bool(true) {
                        "required"
                    } else {
                        "optional"
                    };
                    drift.insert(format!("{key}: missing {req} {expected} field"));
                }
                Some(prop) => {
                    if prop["required"] != field["required"] {
                        drift.insert(format!("{key}: requiredness differs from official HTML"));
                    }
                    let actual = mirror_wire(&prop["type_info"]);
                    if wire_set(&actual) != wire_set(&expected) {
                        drift.insert(format!(
                            "{key}: type is {actual}, official HTML says {expected}"
                        ));
                    }
                }
            }
        }
    }
    drift
}

/// Method drift DOM IR vs custom_v2.json methods.
pub fn method_mirror_drift(ir: &Value, mirror: &Value) -> BTreeSet<String> {
    let mut drift = BTreeSet::new();
    let mirror_methods = mirror["methods"].as_array().cloned().unwrap_or_default();
    let ir_methods = ir["methods"].as_array().cloned().unwrap_or_default();
    for method in &ir_methods {
        let name = method["name"].as_str().unwrap_or("?");
        let Some(m) = named(&mirror_methods, name) else {
            drift.insert(format!("{name}: method absent in mirror"));
            continue;
        };
        let args = m["arguments"].as_array().cloned().unwrap_or_default();
        for arg in method["args"].as_array().cloned().unwrap_or_default() {
            let aname = arg["name"].as_str().unwrap_or("?");
            let key = format!("{name}.{aname}");
            match named(&args, aname) {
                None => {
                    drift.insert(format!("{key}: missing arg"));
                }
                Some(prop) => {
                    if prop["required"] != arg["required"] {
                        drift.insert(format!("{key}: requiredness differs"));
                    }
                    let actual = mirror_wire(&prop["type_info"]);
                    let expected = dom_wire(&arg["type"]);
                    if wire_set(&actual) != wire_set(&expected) {
                        drift.insert(format!("{key}: type is {actual}, IR says {expected}"));
                    }
                }
            }
        }
        if let Some(margs) = m["arguments"].as_array() {
            for a in margs {
                let aname = a["name"].as_str().unwrap_or("?");
                let in_ir = method["args"]
                    .as_array()
                    .is_some_and(|arr| named(arr, aname).is_some());
                if !in_ir {
                    drift.insert(format!("{name}.{aname}: arg in mirror but not in DOM IR"));
                }
            }
        }
        let actual = mirror_wire(&m["return_type"]);
        let expected = dom_wire(&method["return_type"]);
        if wire_set(&actual) != wire_set(&expected) {
            drift.insert(format!(
                "{name}<return>: type is {actual}, IR says {expected}"
            ));
        }
        let dom_mp = method["multipart"] == Value::Bool(true);
        let mirror_mp = m.get("maybe_multipart") == Some(&Value::Bool(true));
        if dom_mp != mirror_mp {
            drift.insert(format!(
                "{name}: multipart IR={dom_mp} mirror={mirror_mp}"
            ));
        }
    }
    for m in &mirror_methods {
        let name = m["name"].as_str().unwrap_or("?");
        if named(&ir_methods, name).is_none() {
            drift.insert(format!("{name}: method in mirror but not in DOM IR"));
        }
    }
    drift
}

// ---- schema.ron ----

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct Schema {
    methods: Vec<Method>,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct Method {
    names: (String, String, String),
    return_ty: Type,
    #[serde(default)]
    multipart: Vec<String>,
    #[serde(default)]
    params: Vec<Param>,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct Param {
    name: String,
    ty: Type,
}

#[allow(non_camel_case_types, dead_code)]
#[derive(Debug, Clone, Deserialize, PartialEq)]
enum Type {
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

/// (wire type, optional) — Url/DateTime are the patch_ty overrides in
/// crates/teloxide-core/src/codegen/patch.rs (String/Integer in HTML).
fn ron_wire(ty: &Type) -> (String, bool) {
    match ty {
        Type::True => ("True".into(), false),
        Type::u8
        | Type::u16
        | Type::u32
        | Type::i32
        | Type::u64
        | Type::i64
        | Type::DateTime => ("Integer".into(), false),
        Type::f64 => ("Float".into(), false),
        Type::bool => ("Boolean".into(), false),
        Type::String | Type::Url => ("String".into(), false),
        Type::Option(inner) => {
            let (w, _) = ron_wire(inner);
            (w, true)
        }
        Type::ArrayOf(inner) => (format!("Array of {}", ron_wire(inner).0), false),
        Type::RawTy(name) => {
            if name == "Recipient" {
                ("Integer or String".into(), false)
            } else {
                (name.clone(), false)
            }
        }
    }
}

/// Method drift DOM IR vs schema.ron (post-patch wire view).
pub fn ron_drift(ir: &Value, root: &Path) -> Result<BTreeSet<String>, Diagnostic> {
    let path = root.join("crates/teloxide-core/schema.ron");
    let text = std::fs::read_to_string(&path).map_err(|e| Diagnostic {
        code: "E_MIRROR_READ",
        path: path.display().to_string(),
        message: e.to_string(),
    })?;
    let schema: Schema = ron::from_str(&text).map_err(|e| Diagnostic {
        code: "E_RON_PARSE",
        path: path.display().to_string(),
        message: e.to_string(),
    })?;
    let mut drift = BTreeSet::new();
    let ir_methods = ir["methods"].as_array().cloned().unwrap_or_default();
    for method in &ir_methods {
        let name = method["name"].as_str().unwrap_or("?");
        let Some(ron) = schema.methods.iter().find(|m| m.names.0 == name) else {
            drift.insert(format!("{name}: method absent in schema.ron"));
            continue;
        };
        for arg in method["args"].as_array().cloned().unwrap_or_default() {
            let aname = arg["name"].as_str().unwrap_or("?");
            let key = format!("{name}.{aname}");
            let Some(param) = ron.params.iter().find(|p| p.name == aname) else {
                drift.insert(format!("{key}: missing param in schema.ron"));
                continue;
            };
            let (rw, optional) = ron_wire(&param.ty);
            let dom_required = arg["required"] == Value::Bool(true);
            if dom_required == optional {
                // required in DOM but Option in RON (or the reverse)
                drift.insert(format!(
                    "{key}: requiredness DOM required={dom_required} ron_optional={optional}"
                ));
            }
            let expected = dom_wire(&arg["type"]);
            if wire_set(&rw) != wire_set(&expected) {
                drift.insert(format!("{key}: type ron={rw}, IR says {expected}"));
            }
        }
        for param in &ron.params {
            let in_ir = method["args"]
                .as_array()
                .is_some_and(|arr| named(arr, &param.name).is_some());
            if !in_ir {
                drift.insert(format!(
                    "{name}.{}: param in schema.ron but not in DOM IR",
                    param.name
                ));
            }
        }
        let (rw, _) = ron_wire(&ron.return_ty);
        let expected = dom_wire(&method["return_type"]);
        if wire_set(&rw) != wire_set(&expected) {
            drift.insert(format!("{name}<return>: type ron={rw}, IR says {expected}"));
        }
        let dom_mp = method["multipart"] == Value::Bool(true);
        if dom_mp != !ron.multipart.is_empty() {
            drift.insert(format!(
                "{name}: multipart DOM={dom_mp} ron={:?}",
                ron.multipart
            ));
        }
    }
    for ron in &schema.methods {
        if !ir_methods
            .iter()
            .any(|m| m["name"].as_str() == Some(ron.names.0.as_str()))
        {
            drift.insert(format!(
                "{}: method in schema.ron but not in DOM IR",
                ron.names.0
            ));
        }
    }
    Ok(drift)
}

fn load_json(path: &Path) -> Result<Value, Diagnostic> {
    let text = std::fs::read_to_string(path).map_err(|e| Diagnostic {
        code: "E_MIRROR_READ",
        path: path.display().to_string(),
        message: e.to_string(),
    })?;
    serde_json::from_str(&text).map_err(|e| Diagnostic {
        code: "E_MIRROR_PARSE",
        path: path.display().to_string(),
        message: e.to_string(),
    })
}

fn pin_compare(label: &str, actual: &BTreeSet<String>, pinned: &BTreeSet<String>) -> Vec<Diagnostic> {
    if actual == pinned {
        return vec![];
    }
    let mut msgs = vec![];
    for d in actual.difference(pinned).take(5) {
        msgs.push(format!("new {label} drift: {d}"));
    }
    for d in pinned.difference(actual).take(5) {
        msgs.push(format!("resolved {label} drift (update the pin deliberately): {d}"));
    }
    msgs.iter()
        .map(|m| Diagnostic {
            code: "E_DRIFT_PIN_CHANGED",
            path: label.to_string(),
            message: m.clone(),
        })
        .collect()
}

/// All mirror comparisons against the teloxide root. Errors are
/// returned as diagnostics; empty means the pinned drift sets match.
pub fn mirror_checks(ir: &Value, root: &Path, tool_dir: &Path) -> Vec<Diagnostic> {
    let mut errors = Vec::new();
    let mirror_path = root.join("crates/teloxide-core/custom_v2.json");
    let mirror = match load_json(&mirror_path) {
        Ok(v) => v,
        Err(d) => return vec![d],
    };

    // Objects: pin is the audit debt file shared with the Python audit.
    let debt_path = root.join("docs/bot-api-10.5/legacy-object-field-debt.json");
    match load_json(&debt_path) {
        Ok(debt) => {
            let pinned: BTreeSet<String> = debt["drift"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let actual = object_mirror_drift(ir, &mirror);
            errors.extend(pin_compare("object-mirror", &actual, &pinned));
        }
        Err(d) => errors.push(d),
    }

    // Methods vs mirror: pinned in method-mirror-drift.json.
    match load_json(&tool_dir.join("method-mirror-drift.json")) {
        Ok(pinned_json) => {
            let pinned: BTreeSet<String> = pinned_json
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let actual = method_mirror_drift(ir, &mirror);
            errors.extend(pin_compare("method-mirror", &actual, &pinned));
        }
        Err(d) => errors.push(d),
    }

    // Methods vs schema.ron: pinned in ron-drift.json.
    match load_json(&tool_dir.join("ron-drift.json")) {
        Ok(pinned_json) => {
            let pinned: BTreeSet<String> = pinned_json
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            match ron_drift(ir, root) {
                Ok(actual) => errors.extend(pin_compare("schema-ron", &actual, &pinned)),
                Err(d) => errors.push(d),
            }
        }
        Err(d) => errors.push(d),
    }

    let _ = sorted_drfit;
    errors
}

/// Regenerate the two tool-local pinned drift files from current inputs.
pub fn emit_drift_pins(ir: &Value, root: &Path, tool_dir: &Path) -> Result<(), Diagnostic> {
    let mirror = load_json(&root.join("crates/teloxide-core/custom_v2.json"))?;
    let write = |name: &str, set: &BTreeSet<String>| -> Result<(), Diagnostic> {
        let values: Vec<Value> = set.iter().map(|s| Value::String(s.clone())).collect();
        let text = serde_json::to_string_pretty(&Value::Array(values)).unwrap() + "\n";
        std::fs::write(tool_dir.join(name), text).map_err(|e| Diagnostic {
            code: "E_MIRROR_WRITE",
            path: name.to_string(),
            message: e.to_string(),
        })
    };
    write(
        "method-mirror-drift.json",
        &method_mirror_drift(ir, &mirror),
    )?;
    write("ron-drift.json", &ron_drift(ir, root)?)?;
    Ok(())
}
