//! Credit to https://github.com/ark0f/tg-bot-api and https://github.com/ENCRYPTEDFOREVER/tg-bot-api/tree/bot_api_9_0
use serde::Deserialize;
use serde_json::Value;

/// Schema side of the codegen checks, now sourced from the DOM IR
/// (`tools/bot-api-dom/expected-ir.json`, generated from the frozen
/// Bot API 10.5 HTML by the pinned DOM provider) instead of the
/// legacy `custom_v2.json` mirror. Conversion preserves the legacy
/// checker representations (including `True` cells becoming
/// `Bool { default: Some(true) }`); the DOM subset/full checks in
/// `test_rust_objects` pin the const-vs-default distinction on the
/// IR side. The legacy mirror survives only as a historical
/// snapshot under `tools/bot-api-dom/legacy/` for pinned drift
/// comparisons in tests and the DOM lane mirrors.
pub fn get_api_schema() -> ApiSchema {
    // Embedded canonical IR (single source with schema::get); the DOM
    // lane CI verifies it is byte-identical to the reproducible
    // golden in tools/bot-api-dom/.
    let text = include_str!("../bot_api_ir.json");
    let ir: Value = serde_json::from_str(text).unwrap();
    from_dom_ir(&ir)
}

fn kind_from_ir(ty: &Value) -> Kind {
    match ty["kind"].as_str().unwrap_or("?") {
        "integer" => Kind::Integer {
            default: ty["default"].as_i64(),
            min: ty["min"].as_i64(),
            max: ty["max"].as_i64(),
            enumeration: ty["one_of"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_i64).collect())
                .unwrap_or_default(),
        },
        "string" => Kind::String {
            default: ty["default"].as_str().map(str::to_owned),
            min_len: ty["min_len"].as_u64(),
            max_len: ty["max_len"].as_u64(),
            enumeration: ty["one_of"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_owned).collect())
                .unwrap_or_default(),
        },
        "bool" => Kind::Bool {
            default: if ty.get("const") == Some(&Value::Bool(true)) {
                Some(true)
            } else {
                ty["default"].as_bool()
            },
        },
        "float" => Kind::Float,
        "reference" => {
            Kind::Reference { reference: ty["name"].as_str().unwrap_or("?").to_string() }
        }
        "array" => Kind::Array { array: Box::new(KindWrapper(kind_from_ir(&ty["items"]))) },
        "or" => Kind::AnyOf {
            any_of: ty["items"]
                .as_array()
                .map(|a| a.iter().map(|i| KindWrapper(kind_from_ir(i))).collect())
                .unwrap_or_default(),
        },
        other => panic!("unknown DOM IR type kind {other}"),
    }
}

fn from_dom_ir(ir: &Value) -> ApiSchema {
    let version_str = ir["source"]["api_version"].as_str().unwrap_or("0.0.0");
    let mut vparts = version_str.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    let version = Version {
        major: vparts.next().unwrap_or(0),
        minor: vparts.next().unwrap_or(0),
        patch: vparts.next().unwrap_or(0),
    };
    let recent = &ir["source"]["recent_changes"];
    let recent_changes = Date {
        year: recent["year"].as_i64().unwrap_or(0) as i32,
        month: recent["month"].as_i64().unwrap_or(0) as u32,
        day: recent["day"].as_i64().unwrap_or(0) as u32,
    };
    let objects = ir["objects"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|o| {
                    let data = match o["kind"].as_str().unwrap_or("?") {
                        "fields" => ObjectData::Properties {
                            properties: o["fields"]
                                .as_array()
                                .map(|fs| {
                                    fs.iter()
                                        .map(|f| Property {
                                            name: f["name"].as_str().unwrap_or("?").to_string(),
                                            description: f["description"]
                                                .as_str()
                                                .unwrap_or("")
                                                .to_string(),
                                            required: f["required"] == Value::Bool(true),
                                            kind: KindWrapper(kind_from_ir(&f["type"])),
                                        })
                                        .collect()
                                })
                                .unwrap_or_default(),
                        },
                        "elements" => ObjectData::AnyOf {
                            any_of: o["elements"]
                                .as_array()
                                .map(|es| es.iter().map(|e| KindWrapper(kind_from_ir(e))).collect())
                                .unwrap_or_default(),
                        },
                        _ => ObjectData::Unknown,
                    };
                    Object {
                        name: o["name"].as_str().unwrap_or("?").to_string(),
                        description: o["description"].as_str().unwrap_or("").to_string(),
                        data,
                        documentation_link: o["docs_link"].as_str().unwrap_or("").to_string(),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let methods = ir["methods"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|m| ApiMethod {
                    name: m["name"].as_str().unwrap_or("?").to_string(),
                    description: m["description"].as_str().unwrap_or("").to_string(),
                    arguments: m["args"]
                        .as_array()
                        .map(|fs| {
                            fs.iter()
                                .map(|f| Argument {
                                    name: f["name"].as_str().unwrap_or("?").to_string(),
                                    description: f["description"]
                                        .as_str()
                                        .unwrap_or("")
                                        .to_string(),
                                    required: f["required"] == Value::Bool(true),
                                    kind: KindWrapper(kind_from_ir(&f["type"])),
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                    maybe_multipart: m["multipart"] == Value::Bool(true),
                    return_type: KindWrapper(kind_from_ir(&m["return_type"])),
                    documentation_link: m["docs_link"].as_str().unwrap_or("").to_string(),
                })
                .collect()
        })
        .unwrap_or_default();
    ApiSchema { version, recent_changes, methods, objects }
}

#[derive(Deserialize, Debug, Clone)]
#[allow(dead_code)]
pub struct ApiSchema {
    pub version: Version,
    pub recent_changes: Date,
    pub methods: Vec<ApiMethod>,
    pub objects: Vec<Object>,
}

#[derive(Deserialize, Debug, Clone)]
#[allow(dead_code)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

#[derive(Deserialize, Debug, Clone)]
#[allow(dead_code)]
pub struct Date {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

#[derive(Debug, Deserialize, Clone, PartialEq)]
#[serde(tag = "type")]
#[serde(rename_all = "snake_case")]
#[allow(dead_code)]
pub enum Kind {
    Integer {
        #[serde(skip_serializing_if = "Option::is_none")]
        default: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        min: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        max: Option<i64>,
        enumeration: Vec<i64>,
    },
    String {
        #[serde(skip_serializing_if = "Option::is_none")]
        default: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        min_len: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        max_len: Option<u64>,
        enumeration: Vec<String>,
    },
    Bool {
        #[serde(skip_serializing_if = "Option::is_none")]
        default: Option<bool>,
    },
    Float,
    /// An arbitrary JSON object, such as a map whose values are opaque JSON.
    Object,
    AnyOf {
        any_of: Vec<KindWrapper>,
    },
    Reference {
        reference: String,
    },
    Array {
        array: Box<KindWrapper>,
    },
    Null,
}

#[derive(Debug, Deserialize, Clone, PartialEq)]
#[serde(transparent)]
pub struct KindWrapper(pub Kind);

#[derive(Debug, Deserialize, Clone)]
#[allow(dead_code)]
pub struct ApiMethod {
    pub name: String,
    pub description: String,
    pub arguments: Vec<Argument>,
    pub maybe_multipart: bool,
    pub return_type: KindWrapper,
    pub documentation_link: String,
}

#[derive(Debug, Deserialize, Clone)]
#[allow(dead_code)]
pub struct Argument {
    pub name: String,
    pub description: String,
    pub required: bool,
    #[serde(rename = "type_info")]
    pub kind: KindWrapper,
}

#[derive(Debug, Deserialize, Clone)]
#[allow(dead_code)]
pub struct Object {
    pub name: String,
    pub description: String,
    #[serde(flatten)]
    pub data: ObjectData,
    pub documentation_link: String,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(tag = "type")]
#[serde(rename_all = "snake_case")]
#[allow(dead_code)]
pub enum ObjectData {
    Properties { properties: Vec<Property> },
    AnyOf { any_of: Vec<KindWrapper> },
    Unknown,
}

#[derive(Debug, Deserialize, Clone)]
#[allow(dead_code)]
pub struct Property {
    pub name: String,
    pub description: String,
    pub required: bool,
    #[serde(rename = "type_info")]
    pub kind: KindWrapper,
}
