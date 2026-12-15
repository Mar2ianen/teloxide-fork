use std::fs;
use tba_parser::{get, MethodArgs, ObjectData, Parsed, Type, BOT_API_DOCS_URL};

fn type_summary(ty: &Type) -> serde_json::Value {
    use serde_json::json;
    match ty {
        Type::Integer {
            default,
            min,
            max,
            one_of,
        } => json!({"kind":"integer", "default":default, "min":min, "max":max, "one_of":one_of}),
        Type::String {
            default,
            min_len,
            max_len,
            one_of,
            const_value,
        } => {
            let mut value = json!({"kind":"string", "default":default, "min_len":min_len, "max_len":max_len, "one_of":one_of});
            if let Some(c) = const_value {
                value["const"] = json!(c);
            }
            value
        }
        Type::Bool { const_value, default } => {
            let mut value = json!({"kind":"bool", "default":default});
            if let Some(c) = const_value {
                value["const"] = json!(c);
            }
            value
        }
        Type::Float => json!({"kind":"float"}),
        Type::Or(types) => {
            json!({"kind":"or", "items":types.iter().map(type_summary).collect::<Vec<_>>()})
        }
        Type::Array(inner) => json!({"kind":"array", "items":type_summary(inner)}),
        Type::Object(name) => json!({"kind":"reference", "name":name}),
    }
}

fn parsed_summary(parsed: &Parsed) -> serde_json::Value {
    use serde_json::json;
    let methods = parsed.methods.iter().map(|method| {
        let has_multipart = matches!(&method.args, MethodArgs::WithMultipart(_));
        let args: Vec<_> = match &method.args {
            MethodArgs::No => vec![],
            MethodArgs::Yes(args) | MethodArgs::WithMultipart(args) => args.iter().map(|arg| json!({
                "name":arg.name, "type":type_summary(&arg.kind), "required":arg.required, "description":arg.description, "description_md":arg.description_md,
                "links":arg.links.iter().map(|(text, href)| json!({"text":text, "href":href})).collect::<Vec<_>>()
            })).collect(),
        };
        json!({"name":method.name, "docs_link":method.docs_link, "return_type":type_summary(&method.return_type), "description":method.description, "description_md":method.description_md,
            "links":method.description_links.iter().map(|(text, href)| json!({"text":text, "href":href})).collect::<Vec<_>>(), "args":args, "hasMultipart":has_multipart})
    }).collect::<Vec<_>>();
    let objects = parsed.objects.iter().map(|object| {
        let data = match &object.data {
            ObjectData::Fields(fields) => json!({"kind":"fields", "fields":fields.iter().map(|field| json!({
                "name":field.name, "type":type_summary(&field.kind), "required":field.required, "description":field.description, "description_md":field.description_md,
                "links":field.links.iter().map(|(text, href)| json!({"text":text, "href":href})).collect::<Vec<_>>()
            })).collect::<Vec<_>>() }),
            ObjectData::Elements(items) => json!({"kind":"elements", "items":items.iter().map(type_summary).collect::<Vec<_>>() }),
            ObjectData::Unknown => json!({"kind":"unknown"}),
        };
        json!({"name":object.name, "docs_link":object.docs_link, "description":object.description, "description_md":object.description_md,
            "links":object.description_links.iter().map(|(text, href)| json!({"text":text, "href":href})).collect::<Vec<_>>(), "string_alternative":tba_parser::semantics::string_alternative(object), "data":data})
    }).collect::<Vec<_>>();
    json!({"version":parsed.version.to_string(), "recent_changes":parsed.recent_changes.to_string(), "methods":methods, "objects":objects, "diagnostics":parsed.diagnostics.iter().map(|d| json!({"kind":d.kind, "field":d.field, "owner":d.owner, "message":d.message})).collect::<Vec<_>>()})
}

fn main() -> anyhow::Result<()> {
    pretty_env_logger::init();

    let url = std::env::args()
        .nth(1)
        .unwrap_or_else(|| BOT_API_DOCS_URL.to_string());

    let api = fs::read_to_string(url)?;
    let parsed = get(&api)?;
    let output = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "summary.json".to_owned());
    fs::write(output, serde_json::to_vec_pretty(&parsed_summary(&parsed))?)?;
    Ok(())
}
