use crate::codegen::schema_check::api_schema::*;
use derive_more::derive::Display;
use serde_json::{Map, Value};

// In schemars if an object references itself its named `#`
fn convert_reference_string(reference: String, initial_object_name: String) -> String {
    reference.trim_start_matches("#/$defs/").replace("#", &initial_object_name).to_string()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Exception {
    RemoveObjectFromChecking { object: String },
    RenameCheckingObject { api_object_name: String, rust_object_name: String },
    IgnoreFieldName { field_name: String },
    IgnoreObjectField { object: String, field_name: String },
    ExpandTelegramReference { reference: String },
    IgnoreFieldRequiredName { field_name: String },
    IgnoreFieldRequiredObjectName { object: String, field_name: String },
}

impl Exception {
    fn to_eval_rust(&self) -> String {
        match self {
            Self::RemoveObjectFromChecking { object } => {
                format!("Exception::RemoveObjectFromChecking {{ object: \"{object}\".to_owned() }}")
            }
            Self::RenameCheckingObject { api_object_name, rust_object_name } => {
                format!(
                    "Exception::RenameCheckingObject {{ api_object_name: \
                     \"{api_object_name}\".to_owned(), rust_object_name: \
                     \"{rust_object_name}\".to_owned() }}"
                )
            }
            Self::IgnoreFieldName { field_name } => {
                format!("Exception::IgnoreFieldName {{ field_name: \"{field_name}\".to_owned() }}")
            }
            Self::IgnoreObjectField { object, field_name } => format!(
                "Exception::IgnoreObjectField {{ object: \"{object}\".to_owned(), field_name: \
                 \"{field_name}\".to_owned() }}"
            ),
            Self::ExpandTelegramReference { reference } => {
                format!(
                    "Exception::ExpandTelegramReference {{ reference: \"{reference}\".to_owned() \
                     }}"
                )
            }
            Self::IgnoreFieldRequiredName { field_name } => format!(
                "Exception::IgnoreFieldRequiredName {{ field_name: \"{field_name}\".to_owned() }}"
            ),
            Self::IgnoreFieldRequiredObjectName { object, field_name } => format!(
                "Exception::IgnoreFieldRequiredObjectName {{ object: \"{object}\".to_owned(), \
                 field_name: \"{field_name}\".to_owned() }}"
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Exceptions {
    exceptions: Vec<Exception>,
}

impl Exceptions {
    pub fn new(exceptions: Vec<Exception>) -> Self {
        Self { exceptions }
    }

    fn extend(&mut self, exceptions: Vec<Exception>) {
        self.exceptions.extend(exceptions);
    }

    fn is_field_ignored(&self, field_name: String) -> bool {
        self.exceptions.contains(&Exception::IgnoreFieldName { field_name })
    }

    fn is_object_field_ignored(&self, object: String, field_name: String) -> bool {
        self.exceptions.contains(&Exception::IgnoreObjectField { object, field_name })
    }

    fn is_object_field_required_ignored(&self, object: String, field_name: String) -> bool {
        self.exceptions.contains(&Exception::IgnoreFieldRequiredObjectName { object, field_name })
    }

    fn is_field_required_ignored(&self, field_name: String) -> bool {
        self.exceptions.contains(&Exception::IgnoreFieldRequiredName { field_name })
    }

    fn is_expand_reference(&self, reference: String) -> bool {
        self.exceptions.contains(&Exception::ExpandTelegramReference { reference })
    }

    fn is_object_removed_from_checking(&self, object: String) -> bool {
        self.exceptions.contains(&Exception::RemoveObjectFromChecking { object })
    }

    fn get_renamed(&self, api_object: String) -> Option<String> {
        for exception in self.exceptions.iter() {
            if let Exception::RenameCheckingObject { api_object_name, rust_object_name } = exception
            {
                if *api_object_name == api_object {
                    return Some(rust_object_name.to_owned());
                }
            }
        }

        None
    }
}

#[derive(Debug, Display)]
pub enum ApiCheckError {
    #[display("Object `{object}` does not have `{field}` field")]
    FieldDoesNotExist { object: String, field: String },
    #[display("Object `{object}` has required `{field}` field, when it is not required")]
    FieldIsNotRequired { object: String, field: String },
    #[display("Object `{object}` has optional `{field}` field, when it is not optional")]
    FieldIsNotOptional { object: String, field: String },
    #[display(
        "`{field}` field of object `{object}` is of type `{raw_type}`, but the actual type is \
         `{actual_type}`"
    )]
    FieldReferenceTyDoesNotMatch {
        object: String,
        field: String,
        raw_type: String,
        actual_type: String,
    },
    #[display(
        "`{field}` field of object `{object}` is of type [{raw_type:?}], but the actual type is \
         [{actual_type:?}]"
    )]
    FieldTyDoesNotMatch { object: String, field: String, raw_type: Kind, actual_type: Kind },
    #[display(
        "`{field}` field of object `{object}` has enum {raw_enum:?}, but the actual enum is \
         {actual_enum:?}"
    )]
    EnumsDoNotMatch {
        object: String,
        field: String,
        raw_enum: Vec<String>,
        actual_enum: Vec<String>,
    },
}

// Helper enum for parsing
#[derive(Debug, Clone, PartialEq)]
pub enum Type {
    String,
    Integer,
    Boolean,
    Number,
    Array,
    Object,
    Null,
    Reference { reference: String },
    Unknown,
}

// Returns if the value is required and its type
fn get_type(prop: &Value, initial_object_name: String) -> (bool, Kind) {
    let mut required = true;
    let mut prop_type: Option<Type> = None;
    let mut item_kind: Option<Kind> = None; // Used for arrays
    let mut string_enumeration: Vec<String> = vec![];

    // Any of is usually either a Recipient or an optional field
    if let Some(any_of) = prop.get("anyOf") {
        if let Some(array) = any_of.as_array() {
            let mut types_array = vec![];
            for variant in array {
                types_array.push(get_type(variant, initial_object_name.clone()).1);
            }

            // This is most likely Recipient with string/int type
            if types_array.len() == 2
                && types_array.contains(&Kind::Reference { reference: "ChatId".to_owned() })
                && types_array.iter().any(|x| {
                    matches!(x, Kind::String { default: _, min_len: _, max_len: _, enumeration: _ })
                })
            {
                // Further checking is pointless, we already know its Recipient
                return (
                    required,
                    Kind::AnyOf {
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
                    },
                );
            } else {
                for variant_type in types_array.clone() {
                    match variant_type {
                        Kind::Null => required = false,
                        Kind::Reference { reference } => {
                            prop_type = Some(Type::Reference { reference })
                        }
                        unreachable_type => unreachable!(
                            "Object `{initial_object_name}`: Nothing else should be in anyOf, the \
                             type is {unreachable_type:?}, all types are: {types_array:?}"
                        ),
                    }
                }
            }
        }
    } else if let Some(r) = prop.get("$ref") {
        if let Some(s) = r.as_str() {
            required = true;
            prop_type = Some(Type::Reference {
                reference: convert_reference_string(s.to_owned(), initial_object_name.clone()),
            });
        }
    } else if let Some(ty) = prop.get("type") {
        if ty.is_array() {
            let arr = ty.as_array().unwrap();

            for t in arr {
                if t == "null" {
                    required = false;
                } else {
                    prop_type = Some(parse_type(t));
                }
            }
        } else {
            required = true;
            prop_type = Some(parse_type(ty));
        }
    } else if let Some(one_of) = prop.get("oneOf") {
        // If its oneOf, its probably an enum, probably of String
        if let Some(array) = one_of.as_array() {
            // Just extract the type while checking, if all elements are of the
            // same type
            let mut all_variant_type = None;
            for variant in array {
                // `true`/`false` variant schemas (e.g. a preserved
                // unknown fallback carrying `serde_json::Value`, whose
                // schemars schema is `true`) contribute no type
                // information; skip them like the `IgnoreObjectField`
                // escape hatch, but only for this variant (#561).
                if matches!(variant, serde_json::Value::Bool(_)) {
                    continue;
                }
                let variant_type = get_type(variant, initial_object_name.clone()).1;

                if all_variant_type.is_none() {
                    all_variant_type = Some(variant_type.clone())
                } else if std::mem::discriminant(&all_variant_type.clone().unwrap())
                    != std::mem::discriminant(&variant_type)
                {
                    panic!(
                        "Object `{initial_object_name}`: oneOf variant has a different type. \
                         Initial type: {all_variant_type:?}, got type: {variant_type:?}"
                    );
                }

                // Saves all string enum variants to check later
                if let Kind::String { default: _, min_len: _, max_len: _, enumeration } =
                    variant_type
                {
                    string_enumeration.extend(enumeration);
                }
            }

            if all_variant_type.is_none() {
                panic!("Object `{initial_object_name}`: oneOf variants has no type");
            }

            if let Some(Kind::String { default: _, min_len: _, max_len: _, enumeration }) =
                &mut all_variant_type
            {
                *enumeration = string_enumeration
            }

            return (required, all_variant_type.unwrap());
        }
    } else {
        panic!("Object `{initial_object_name}`: No type source was found, {prop:?}")
    }

    if prop_type == Some(Type::Array) {
        if let Some(item) = prop.get("items") {
            item_kind = Some(get_type(item, initial_object_name.clone()).1);
        } else {
            panic!("Object `{initial_object_name}`: Array without items!");
        }
    } else if prop_type == Some(Type::String) {
        if let Some(enumeration) = prop.get("enum").and_then(|x| x.as_array()) {
            string_enumeration.extend(
                enumeration
                    .iter()
                    .map(|x| x.as_str().expect("enum variant is not a string").to_owned())
                    .collect::<Vec<String>>(),
            );
        } else if let Some(one_variant) = prop.get("const").and_then(|x| x.as_str()) {
            string_enumeration.push(one_variant.to_owned());
        }
    }

    let prop_kind = match (prop_type, item_kind) {
        (Some(Type::Integer), None) => {
            Kind::Integer { default: None, min: None, max: None, enumeration: vec![] }
        }
        (Some(Type::String), None) => Kind::String {
            default: None,
            min_len: None,
            max_len: None,
            enumeration: string_enumeration,
        },
        (Some(Type::Number), None) => Kind::Float,
        (Some(Type::Object), None) => Kind::Object,
        (Some(Type::Null), None) => Kind::Null,
        (Some(Type::Boolean), None) => Kind::Bool { default: None },
        (Some(Type::Reference { reference }), None) => Kind::Reference { reference },
        (Some(Type::Array), Some(array_type)) => {
            Kind::Array { array: Box::new(KindWrapper(array_type)) }
        }
        (prop_type, item_kind) => unreachable!(
            "Object `{initial_object_name}`: Any other doesn't make sense. Prop type: \
             {prop_type:?}; Item kind: {item_kind:?}"
        ),
    };

    (required, prop_kind)
}

fn parse_type(val: &Value) -> Type {
    match val.as_str() {
        Some("string") => Type::String,
        Some("integer") => Type::Integer,
        Some("boolean") => Type::Boolean,
        Some("number") => Type::Number,
        Some("array") => Type::Array,
        Some("object") => Type::Object,
        Some("null") => Type::Null,
        _ => Type::Unknown,
    }
}

// Converts an array of references (usually from oneOf or anyOf) and returns an
// array of fields, including duplicates
fn extract_fields_from_references_array(
    array: Vec<Value>,
    official_types: Vec<String>,
    references: &Value,
    initial_object_name: String,
    most_fields_are_optional: bool,
    all_fields_are_optional: bool, // The difference between them is that if code detects that some
    // field exists in all references, all_fields_are_optional will still make
    // them optional
    exceptions: &Exceptions,
) -> Vec<Property> {
    let mut fields = vec![];

    // Gets all of the fields in one big array
    for value in array.clone() {
        if value.get("type").map(Value::as_str) == Some("object".into()) {
            let x = get_fields_of_rust_object(
                &value,
                official_types.clone(),
                references,
                initial_object_name.clone(),
                false, // If `most_fields_are_optional` is true, the fields will be made optional
                // later
                exceptions,
            );
            fields.extend(x);
            continue;
        }

        let (required, field_type) = get_type(&value, initial_object_name.clone());

        if let Kind::Reference { reference } = field_type {
            let reference_object = references.get(reference).unwrap();

            fields.extend(get_fields_of_rust_object(
                reference_object,
                official_types.clone(),
                references,
                initial_object_name.clone(),
                !required,
                exceptions,
            ));
        } else {
            continue; // Its probably an empty field like
                      // ButtonRequest::Location
        }
    }

    let fields_clone = fields.clone();

    // If some field appears as much times are there are references, its in
    // every single reference, and is required. Otherwise - make it optional.
    for field in fields.iter_mut() {
        let fields_count = fields_clone
            .iter()
            .filter(|x| {
                // The fields have to be required in the first place to retain
                // it
                x.name == field.name && x.kind == field.kind && field.required && x.required
            })
            .count();
        if fields_count == array.len() {
            if all_fields_are_optional {
                field.required = false;
            } // Otherwise - do nothing, the field is required
        } else if most_fields_are_optional || all_fields_are_optional {
            field.required = false
        }
    }

    fields
}

// If the reference is a wrapper, like `PollId`, it will expand it to String or
// Integer
fn expand_reference(
    references: &Value,
    reference: String,
    field_name: String,
    initial_object_name: String,
) -> Option<Kind> {
    let reference_object = references
        .get(&reference)
        .unwrap_or_else(|| panic!("Reference does not exist, {field_name}, {reference}"));

    // Expand primitive ID wrappers, not semantic unions such as RichText.
    // A recursive anyOf is a named wire type, even when the check schema
    // only mentions it through a field reference.
    if let Some(variants) = reference_object.get("anyOf").and_then(Value::as_array) {
        let is_recipient = variants.len() == 2
            && variants.iter().any(|v| v.get("type").and_then(Value::as_str) == Some("string"))
            && variants
                .iter()
                .any(|v| v.get("$ref").and_then(Value::as_str) == Some("#/$defs/ChatId"));
        if !is_recipient {
            return None;
        }
    }
    // A check if its really a wrapper and not smth like FileMeta
    if reference_object.get("type").and_then(|x| x.as_str()) != Some("object") {
        let (reference_required, reference_kind) =
            get_type(reference_object, initial_object_name.clone());

        assert!(
            reference_required,
            "Required assertion is false: {initial_object_name}, field: {field_name}"
        );

        return Some(reference_kind);
    }

    None
}

// Gets an array of properties and returns their parsed values
fn extract_fields_from_properties_object(
    rust_object: &Map<String, Value>,
    official_types: Vec<String>,
    references: &Value,
    initial_object_name: String,
    all_fields_are_optional: bool,
    exceptions: &Exceptions,
) -> Vec<Property> {
    let mut fields = vec![];

    for (name, prop) in rust_object {
        // Some custom-serde union fields have no faithful schemars shape. Skip
        // these before walking their schema, which may contain unsupported JSON
        // values.
        if exceptions.is_field_ignored(name.clone())
            || exceptions.is_object_field_ignored(initial_object_name.clone(), name.clone())
        {
            continue;
        }

        let (required, mut kind) = get_type(prop, initial_object_name.clone());

        // Here we flatten the types like ChatId and others
        if let Kind::Reference { ref reference } = kind {
            // If its a reference that isnt in official types, its probably a
            // wrapper for a type
            if !official_types.contains(reference)
                // Some official types are still in need of being expanded, like InputFile
                || exceptions.is_expand_reference(reference.to_owned())
            {
                if let Some(reference_kind) = expand_reference(
                    references,
                    reference.to_owned(),
                    name.to_owned(),
                    initial_object_name.clone(),
                ) {
                    kind = reference_kind
                }
            }
        } else if let Kind::Array { ref array } = kind {
            if let Kind::Reference { ref reference } = array.0 {
                if !official_types.contains(reference)
                    || exceptions.is_expand_reference(reference.to_owned())
                {
                    if let Some(reference_kind) = expand_reference(
                        references,
                        reference.to_owned(),
                        name.to_owned(),
                        initial_object_name.clone(),
                    ) {
                        kind = Kind::Array { array: Box::new(KindWrapper(reference_kind)) }
                    }
                }
            }
        }
        fields.push(Property {
            name: name.to_owned(),
            description: prop
                .get("description")
                .unwrap_or(&Value::String(String::new()))
                .as_str()
                .unwrap_or("")
                .to_owned(),
            required: required && !all_fields_are_optional,
            kind: KindWrapper(kind),
        });
    }

    fields
}

// Adds new fields while removing duplicates
fn extend_fields(fields: &mut Vec<Property>, new_fields: Vec<Property>) {
    for field in new_fields {
        if fields.iter().any(|x| x.name == field.name) {
            continue;
        }

        fields.push(field);
    }
}

fn get_fields_of_rust_object(
    rust_object: &Value,
    official_types: Vec<String>,
    references: &Value,
    initial_object_name: String,
    all_fields_are_optional: bool,
    exceptions: &Exceptions,
) -> Vec<Property> {
    let mut fields = vec![];
    let empty_array = Value::Array(vec![]);
    let empty_obj = Value::Null;

    if let Some(props) = rust_object.get("properties").unwrap_or(&empty_obj).as_object() {
        extend_fields(
            &mut fields,
            extract_fields_from_properties_object(
                props,
                official_types.clone(),
                references,
                initial_object_name.clone(),
                all_fields_are_optional,
                exceptions,
            ),
        );
    }

    if let Some(one_of) = rust_object.get("oneOf").unwrap_or(&empty_array).as_array() {
        extend_fields(
            &mut fields,
            extract_fields_from_references_array(
                one_of.to_vec(),
                official_types.clone(),
                references,
                initial_object_name.clone(),
                true,
                all_fields_are_optional,
                exceptions,
            ),
        );
    }

    if let Some(any_of) = rust_object.get("anyOf").unwrap_or(&empty_array).as_array() {
        extend_fields(
            &mut fields,
            extract_fields_from_references_array(
                any_of.to_vec(),
                official_types.clone(),
                references,
                initial_object_name.clone(),
                true,
                all_fields_are_optional,
                exceptions,
            ),
        );
    }

    if let Some(ref_string) = rust_object.get("$ref").unwrap_or(&empty_obj).as_str() {
        let reference_object = references
            .get(convert_reference_string(ref_string.to_owned(), initial_object_name.clone()))
            .unwrap();
        extend_fields(
            &mut fields,
            get_fields_of_rust_object(
                reference_object,
                official_types.clone(),
                references,
                initial_object_name.clone(),
                all_fields_are_optional,
                exceptions,
            ),
        );
    }

    fields
}

fn check_struct_kind(
    rust_kind: &Kind,
    api_kind: &Kind,
    field_name: String,
    object_name: String,
    errors: &mut Vec<ApiCheckError>,
) {
    // Basic check so that if one field is Bool, but is supposed to be an
    // Integer it is caught
    if std::mem::discriminant(rust_kind) != std::mem::discriminant(api_kind) {
        errors.push(ApiCheckError::FieldTyDoesNotMatch {
            object: object_name,
            field: field_name,
            raw_type: rust_kind.clone(),
            actual_type: api_kind.clone(),
        });
    } else if let (
        Kind::Reference { reference: rust_reference },
        Kind::Reference { reference: api_reference },
    ) = (rust_kind, api_kind)
    {
        if rust_reference != api_reference {
            errors.push(ApiCheckError::FieldReferenceTyDoesNotMatch {
                object: object_name,
                field: field_name,
                raw_type: rust_reference.to_owned(),
                actual_type: api_reference.to_owned(),
            });
        }
    } else if let (Kind::Array { array: rust_array }, Kind::Array { array: api_array }) =
        (rust_kind, api_kind)
    {
        check_struct_kind(&rust_array.0, &api_array.0, field_name, object_name, errors);
    } else if let (
        Kind::String { default: _, min_len: _, max_len: _, enumeration: mut rust_enum },
        Kind::String { default: _, min_len: _, max_len: _, enumeration: mut api_enum },
    ) = (rust_kind.clone(), api_kind.clone())
    {
        // We check only if the existing enums are all good, if any one of these
        // is empty then there's nothing to check
        if !api_enum.is_empty() && !rust_enum.is_empty() {
            rust_enum.sort();
            api_enum.sort();
            if rust_enum != api_enum {
                errors.push(ApiCheckError::EnumsDoNotMatch {
                    object: object_name,
                    field: field_name,
                    raw_enum: rust_enum.to_vec(),
                    actual_enum: api_enum.to_vec(),
                });
            }
        }
    }
}

fn check_struct_field(
    rust_field: &Property,
    api_field: &Property,
    field_name: String,
    object_name: String,
    errors: &mut Vec<ApiCheckError>,
    exceptions: &Exceptions,
) {
    if exceptions.is_field_ignored(field_name.clone())
        || exceptions.is_object_field_ignored(object_name.clone(), field_name.clone())
    {
        return;
    }

    let rust_kind = rust_field.kind.0.clone();
    let api_kind = api_field.kind.0.clone();

    check_struct_kind(&rust_kind, &api_kind, field_name.clone(), object_name.clone(), errors);

    if exceptions.is_field_required_ignored(field_name.clone())
        || exceptions.is_object_field_required_ignored(object_name.clone(), field_name.clone())
    {
        return;
    }

    // We have a lot skip_serializing_if for bools
    if !matches!(rust_kind, Kind::Bool { default: _ }) {
        if rust_field.required && !api_field.required {
            errors
                .push(ApiCheckError::FieldIsNotRequired { object: object_name, field: field_name });
        } else if !rust_field.required && api_field.required {
            errors
                .push(ApiCheckError::FieldIsNotOptional { object: object_name, field: field_name });
        }
    }
}

// Gets all the fields out of the check schema object
fn get_fields_of_api_object(api_schema: ApiSchema, api_object: Object) -> Vec<Property> {
    let mut fields = vec![];

    match api_object.data.clone() {
        ObjectData::Properties { properties } => fields.extend(properties),
        ObjectData::AnyOf { any_of } => {
            let mut reference_fields_arrays = vec![];

            // First, we convert an array of references into an array of their
            // fields
            for value in any_of {
                if let Kind::Reference { reference } = value.0 {
                    let reference_object =
                        api_schema.objects.iter().find(|x| x.name == reference).unwrap();
                    let reference_fields =
                        get_fields_of_api_object(api_schema.clone(), reference_object.clone());

                    reference_fields_arrays.push(reference_fields);
                } else {
                    unreachable!("anyOf has not a reference");
                }
            }

            let reference_fields_arrays_clone = reference_fields_arrays.clone();

            // Second, we check them and add them to `fields`
            for reference_fields_array in reference_fields_arrays.iter_mut() {
                for reference_field in reference_fields_array.iter_mut() {
                    // This basically checks if all references have the same
                    // field. If yes, it is required. If not - set the required
                    // to false
                    if !(reference_fields_arrays_clone.iter().all(|x| {
                        x.iter().any(|y| {
                            y.name == reference_field.name
                                && y.kind == reference_field.kind
                                && y.required
                        })
                    })) {
                        reference_field.required = false;
                    }
                }
                extend_fields(&mut fields, reference_fields_array.to_vec());
            }
        }
        ObjectData::Unknown => {
            // Its an empty object
            fields = vec![];
        }
    }

    fields
}

pub fn check_object(
    api_schema: ApiSchema,
    rust_object: schemars::Schema,
    api_object_name: String,
    errors: &mut Vec<ApiCheckError>,
    exceptions: &Exceptions,
) {
    let official_types: Vec<String> = api_schema.objects.iter().map(|x| x.name.clone()).collect();
    let initial_object_name = rust_object.get("title").unwrap().as_str().unwrap().to_owned();

    let api_objects = api_schema.objects.clone();
    let api_object = api_objects.iter().find(|x| x.name == api_object_name).unwrap();

    let empty_object = Value::Object(serde_json::Map::new());
    let references = rust_object.get("$defs").unwrap_or(&empty_object);

    let rust_fields = get_fields_of_rust_object(
        rust_object.as_value(),
        official_types,
        references,
        initial_object_name.clone(),
        false,
        exceptions,
    );

    let api_fields = get_fields_of_api_object(api_schema, api_object.clone());

    for api_field in api_fields {
        if let Some(rust_field) = rust_fields.iter().find(|x| x.name == api_field.name) {
            check_struct_field(
                rust_field,
                &api_field,
                api_field.name.clone(),
                initial_object_name.clone(),
                errors,
                exceptions,
            );
        } else if !exceptions.is_field_ignored(api_field.name.clone())
            && !exceptions
                .is_object_field_ignored(initial_object_name.clone(), api_field.name.clone())
        {
            errors.push(ApiCheckError::FieldDoesNotExist {
                object: initial_object_name.clone(),
                field: api_field.name.clone(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        codegen::{ensure_file_contents, project_root, reformat},
        types::Message,
    };
    use schemars::schema_for;

    // Purely for manual testing
    #[test]
    fn test_rust_object_types() {
        let api_schema = get_api_schema();

        // Fields that are usually problematic are better to skip completely
        let exceptions = Exceptions::new(vec![
            Exception::ExpandTelegramReference { reference: "InputFile".to_owned() },
            Exception::IgnoreObjectField {
                object: "ChatMember".to_owned(),
                field_name: "status".to_owned(),
            },
            Exception::IgnoreObjectField {
                object: "MessageReactionUpdated".to_owned(),
                field_name: "user".to_owned(),
            },
            Exception::IgnoreObjectField {
                object: "MessageReactionUpdated".to_owned(),
                field_name: "actor_chat".to_owned(),
            },
            Exception::IgnoreObjectField {
                object: "PollAnswer".to_owned(),
                field_name: "user".to_owned(),
            },
            Exception::IgnoreObjectField {
                object: "PollAnswer".to_owned(),
                field_name: "voter_chat".to_owned(),
            },
            Exception::IgnoreObjectField {
                object: "InaccessibleMessage".to_owned(),
                field_name: "date".to_owned(),
            },
            Exception::IgnoreObjectField {
                object: "User".to_owned(),
                field_name: "supports_inline_queries".to_owned(),
            },
            Exception::IgnoreObjectField {
                object: "User".to_owned(),
                field_name: "has_main_web_app".to_owned(),
            },
            Exception::IgnoreObjectField {
                object: "User".to_owned(),
                field_name: "can_connect_to_business".to_owned(),
            },
            Exception::IgnoreObjectField {
                object: "User".to_owned(),
                field_name: "can_read_all_group_messages".to_owned(),
            },
            Exception::IgnoreObjectField {
                object: "User".to_owned(),
                field_name: "can_join_groups".to_owned(),
            },
            Exception::IgnoreFieldRequiredObjectName {
                object: "File".to_owned(),
                field_name: "file_path".to_owned(),
            },
            Exception::IgnoreFieldRequiredObjectName {
                object: "InputSticker".to_owned(),
                field_name: "keywords".to_owned(),
            },
            Exception::IgnoreFieldRequiredObjectName {
                object: "TextQuote".to_owned(),
                field_name: "entities".to_owned(),
            },
            Exception::IgnoreFieldRequiredObjectName {
                object: "KeyboardMarkup".to_owned(),
                field_name: "input_field_placeholder".to_owned(),
            },
            Exception::IgnoreFieldRequiredObjectName {
                object: "KeyboardButtonRequestUsers".to_owned(),
                field_name: "max_quantity".to_owned(),
            },
            Exception::IgnoreFieldRequiredObjectName {
                object: "SuccessfulPayment".to_owned(),
                field_name: "order_info".to_owned(),
            },
            Exception::IgnoreFieldRequiredObjectName {
                object: "PreCheckoutQuery".to_owned(),
                field_name: "order_info".to_owned(),
            },
            Exception::IgnoreFieldRequiredObjectName {
                object: "MaybeInaccessibleMessage".to_owned(),
                field_name: "date".to_owned(),
            },
            Exception::IgnoreFieldRequiredName { field_name: "file_size".to_owned() },
            Exception::IgnoreFieldName { field_name: "source".to_owned() },
            Exception::IgnoreFieldName { field_name: "sticker_type".to_owned() },
            Exception::IgnoreFieldName { field_name: "transaction_type".to_owned() },
            Exception::IgnoreFieldName { field_name: "type".to_owned() },
        ]);

        let mut errors = vec![];

        check_object(
            api_schema.clone(),
            schema_for!(Message),
            "Message".to_owned(),
            &mut errors,
            &exceptions,
        );

        if !errors.is_empty() {
            let mut errors_string = String::new();
            for (i, error) in errors.iter().enumerate() {
                errors_string = format!("{errors_string}\n\n{}. {error}", i + 1);
            }
            panic!(
                "check schema does not match the rust types. The errors are:\n\n{errors_string}",
            );
        }
    }

    #[test]
    fn get_type_accepts_opaque_json_objects() {
        let schema = serde_json::json!({
            "type": "object",
            "additionalProperties": true
        });

        assert_eq!(get_type(&schema, "Message".to_owned()), (true, Kind::Object));
    }

    // Appended verbatim to the generated test_rust_objects file: the
    // parallel DOM-IR subset check (tools/bot-api-dom). Kept as a raw
    // literal so the format! template above needs no brace escaping.
    const DOM_IR_SUBSET_HELPERS: &str = r#"

// ---- Parallel DOM-IR subset check (Bot API 10.5 DOM lane) ----
//
// Runs inside test_rust_objects alongside the legacy custom_v2.json
// check; neither replaces the other yet. The subset is chosen where
// the two pictures are known to diverge on the frozen 10.5 snapshot:
//   * Video.qualities, ReplyParameters.poll_option_id,
//     BotCommand.is_ephemeral, ChatJoinRequest.query_id are documented
//     in the HTML and present in the DOM IR, but absent from the legacy
//     mirror, so the old check cannot see them at all.
//   * BotFullInfo.is_bot is a `True` type cell in HTML: DOM IR carries
//     const:true + required. Rust exposes a plain bool (known #250
//     gap, pinned in tools/bot-api-dom); this check asserts the IR
//     side only and does not re-litigate the Rust shape here.
//   * User.is_bot is a plain Boolean (contrast with the row above) and
//     ChecklistTask.completed_by_chat is present in all three sources.

fn dom_ir_subset_wire(ty: &serde_json::Value) -> String {
    match ty.get("kind").and_then(serde_json::Value::as_str) {
        Some("bool") => {
            if ty.get("const") == Some(&serde_json::Value::Bool(true)) {
                "True".to_owned()
            } else {
                "Boolean".to_owned()
            }
        }
        Some("string") => "String".to_owned(),
        Some("integer") => "Integer".to_owned(),
        Some("float") => "Float".to_owned(),
        Some("reference") => ty["name"].as_str().unwrap_or("?").to_owned(),
        Some("array") => format!("Array of {}", dom_ir_subset_wire(&ty["items"])),
        Some("or") => ty["items"]
            .as_array()
            .map(|items| {
                items.iter().map(dom_ir_subset_wire).collect::<Vec<_>>().join(" or ")
            })
            .unwrap_or_default(),
        other => format!("{other:?}"),
    }
}

fn check_dom_ir_subset_on(ir: &serde_json::Value) -> Result<(), String> {
    // (object, field, required, wire type in the frozen HTML table)
    const EXPECTED: &[(&str, &str, bool, &str)] = &[
        ("BotFullInfo", "is_bot", true, "True"),
        ("User", "is_bot", true, "Boolean"),
        ("User", "is_premium", false, "True"),
        ("Video", "qualities", false, "Array of VideoQuality"),
        ("ReplyParameters", "poll_option_id", false, "String"),
        ("BotCommand", "is_ephemeral", false, "Boolean"),
        ("ChatJoinRequest", "query_id", false, "String"),
        ("ChecklistTask", "completed_by_chat", false, "Chat"),
    ];
    let objects = ir["objects"].as_array().ok_or("DOM IR: objects array missing")?;
    for &(object, field, required, wire) in EXPECTED {
        let obj = objects
            .iter()
            .find(|o| o["name"] == object)
            .ok_or_else(|| format!("DOM IR missing object {object}"))?;
        let found = obj["fields"]
            .as_array()
            .and_then(|fields| fields.iter().find(|f| f["name"] == field))
            .ok_or_else(|| format!("DOM IR missing documented field {object}.{field}"))?;
        if found["required"] != required {
            return Err(format!(
                "DOM IR {object}.{field}: required={} != documented {required}",
                found["required"]
            ));
        }
        let actual = dom_ir_subset_wire(&found["type"]);
        if actual != wire {
            return Err(format!(
                "DOM IR {object}.{field}: type {actual} != documented {wire}"
            ));
        }
    }
    Ok(())
}

fn dom_ir() -> serde_json::Value {
    // Embedded canonical IR: single source with schema::get().
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/codegen/bot_api_ir.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&text).expect("DOM IR golden parses")
}

fn dom_mirror_wire(info: &serde_json::Value) -> String {
    match info.get("type").and_then(serde_json::Value::as_str) {
        Some("reference") => {
            let name = info["reference"].as_str().unwrap_or("?");
            if name == "Recipient" {
                "Integer or String".to_owned()
            } else {
                name.to_owned()
            }
        }
        Some("array") => format!("Array of {}", dom_mirror_wire(&info["array"])),
        Some("any_of") => info["any_of"]
            .as_array()
            .map(|items| {
                items.iter().map(dom_mirror_wire).collect::<Vec<_>>().join(" or ")
            })
            .unwrap_or_default(),
        Some("bool") => {
            if info.get("default") == Some(&serde_json::Value::Bool(true)) {
                "True".to_owned()
            } else {
                "Boolean".to_owned()
            }
        }
        Some("integer") => "Integer".to_owned(),
        Some("float") => "Float".to_owned(),
        Some("string") => "String".to_owned(),
        Some("object") => "Object".to_owned(),
        Some("null") => "Null".to_owned(),
        other => format!("{other:?}"),
    }
}

fn dom_wire_set(wire: &str) -> Vec<String> {
    let normalized = wire.replace(", ", " or ").replace(" and ", " or ");
    let mut parts: Vec<String> = normalized
        .split(" or ")
        .map(|p| p.trim().to_owned())
        .filter(|p| !p.is_empty())
        .collect();
    parts.sort();
    parts
}

/// Full object coverage: DOM IR vs the legacy mirror, pinned to the
/// same 196-entry debt list the Python audit uses
/// (docs/bot-api-10.5/legacy-object-field-debt.json). Any new or
/// resolved divergence fails until the pin is updated deliberately.
fn check_dom_ir_full_objects_on(
    ir: &serde_json::Value,
    mirror: &serde_json::Value,
    pinned: &std::collections::BTreeSet<String>,
) -> Result<(), String> {
    let mut drift = std::collections::BTreeSet::new();
    let mirror_objects = mirror["objects"].as_array().ok_or("mirror objects missing")?;
    for object in ir["objects"].as_array().ok_or("DOM IR objects missing")? {
        if object["kind"] != "fields" {
            continue;
        }
        let name = object["name"].as_str().unwrap_or("?");
        let mobj = mirror_objects
            .iter()
            .find(|o| o["name"] == name);
        let shape = mobj.and_then(|o| o["type"].as_str()).unwrap_or("absent");
        if shape != "properties" {
            drift.insert(format!("{name}: object field table represented as {shape}"));
            continue;
        }
        let props = mobj.unwrap()["properties"].as_array().cloned().unwrap_or_default();
        for field in object["fields"].as_array().cloned().unwrap_or_default() {
            let fname = field["name"].as_str().unwrap_or("?");
            let key = format!("{name}.{fname}");
            let expected = dom_ir_subset_wire(&field["type"]);
            match props.iter().find(|p| p["name"] == fname) {
                None => {
                    let req = if field["required"] == serde_json::Value::Bool(true) {
                        "required"
                    } else {
                        "optional"
                    };
                    drift.insert(format!("{key}: missing {req} {expected} field"));
                }
                Some(prop) => {
                    if prop["required"] != field["required"] {
                        drift.insert(format!(
                            "{key}: requiredness differs from official HTML"
                        ));
                    }
                    let actual = dom_mirror_wire(&prop["type_info"]);
                    if dom_wire_set(&actual) != dom_wire_set(&expected) {
                        drift.insert(format!(
                            "{key}: type is {actual}, official HTML says {expected}"
                        ));
                    }
                }
            }
        }
    }
    if drift == *pinned {
        return Ok(());
    }
    let mut msg = String::from("DOM IR object drift pin changed:");
    for d in drift.difference(pinned).take(5) {
        msg.push_str(&format!("\n  new drift: {d}"));
    }
    for d in pinned.difference(&drift).take(5) {
        msg.push_str(&format!("\n  resolved drift (update pin): {d}"));
    }
    Err(msg)
}

fn check_dom_ir_subset() {
    let ir = dom_ir();
    if let Err(error) = check_dom_ir_subset_on(&ir) {
        panic!("DOM IR subset check failed: {error}");
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mirror: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("../../tools/bot-api-dom/legacy/custom_v2.json"))
            .expect("read legacy custom_v2.json snapshot"),
    )
    .expect("legacy custom_v2.json snapshot parses");
    let debt: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(
            root.join("../../docs/bot-api-10.5/legacy-object-field-debt.json"),
        )
        .expect("read legacy-object-field-debt.json"),
    )
    .expect("legacy debt pin parses");
    let pinned: std::collections::BTreeSet<String> = debt["drift"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    if let Err(error) = check_dom_ir_full_objects_on(&ir, &mirror, &pinned) {
        panic!("{error}");
    }
}

#[test]
fn dom_subset_rejects_deleted_required_field() {
    // Deleting a documented required field must fail the NEW check
    // specifically, on the IR it actually reads.
    let mut ir = dom_ir();
    for object in ir["objects"].as_array_mut().unwrap() {
        if object["name"] == "BotFullInfo" {
            object["fields"].as_array_mut().unwrap().retain(|f| f["name"] != "is_bot");
        }
    }
    assert!(check_dom_ir_subset_on(&ir).is_err());
}

#[test]
fn dom_subset_rejects_deleted_optional_field() {
    let mut ir = dom_ir();
    for object in ir["objects"].as_array_mut().unwrap() {
        if object["name"] == "Video" {
            object["fields"].as_array_mut().unwrap().retain(|f| f["name"] != "qualities");
        }
    }
    assert!(check_dom_ir_subset_on(&ir).is_err());
}
"#;

    #[test]
    fn codegen_types_checking() {
        let generator = "codegen_schema_types_check";
        let codegen_path =
            project_root().join("src/codegen/schema_check/rust_types_check_tests.rs");

        // These are exceptions that apply to the types and objects
        // Fields that are usually problematic are better to skip completely
        let mut exceptions = Exceptions::new(vec![
            // The `type` fields is usually a serde tag, and its messy
            Exception::IgnoreFieldName { field_name: "type".to_owned() },
            Exception::IgnoreFieldName { field_name: "transaction_type".to_owned() },
            Exception::IgnoreFieldName { field_name: "sticker_type".to_owned() },
            Exception::IgnoreFieldName { field_name: "source".to_owned() },
        ]);

        // Fields that usually have something different with Option<>
        exceptions.extend(vec![
            // file_size has a fallback
            Exception::IgnoreFieldRequiredName { field_name: "file_size".to_owned() },
            // It is not a struct field: the wire value is the constant 0
            // discriminator
            Exception::IgnoreFieldRequiredObjectName {
                object: "MaybeInaccessibleMessage".to_owned(),
                field_name: "date".to_owned(),
            },
            // They have a default
            Exception::IgnoreFieldRequiredObjectName {
                object: "PreCheckoutQuery".to_owned(),
                field_name: "order_info".to_owned(),
            },
            Exception::IgnoreFieldRequiredObjectName {
                object: "SuccessfulPayment".to_owned(),
                field_name: "order_info".to_owned(),
            },
            Exception::IgnoreFieldRequiredObjectName {
                object: "KeyboardButtonRequestUsers".to_owned(),
                field_name: "max_quantity".to_owned(),
            },
            Exception::IgnoreFieldRequiredObjectName {
                object: "KeyboardMarkup".to_owned(),
                field_name: "input_field_placeholder".to_owned(),
            },
            Exception::IgnoreFieldRequiredObjectName {
                object: "TextQuote".to_owned(),
                field_name: "entities".to_owned(),
            },
            Exception::IgnoreFieldRequiredObjectName {
                object: "InputSticker".to_owned(),
                field_name: "keywords".to_owned(),
            },
            Exception::IgnoreFieldRequiredObjectName {
                object: "File".to_owned(),
                field_name: "file_path".to_owned(),
            },
        ]);

        // Some fields in objects need to be ignored
        exceptions.extend(vec![
            // `User` has a separation with `Me`
            Exception::IgnoreObjectField {
                object: "User".to_owned(),
                field_name: "can_join_groups".to_owned(),
            },
            Exception::IgnoreObjectField {
                object: "User".to_owned(),
                field_name: "can_read_all_group_messages".to_owned(),
            },
            Exception::IgnoreObjectField {
                object: "User".to_owned(),
                field_name: "can_connect_to_business".to_owned(),
            },
            Exception::IgnoreObjectField {
                object: "User".to_owned(),
                field_name: "has_main_web_app".to_owned(),
            },
            Exception::IgnoreObjectField {
                object: "User".to_owned(),
                field_name: "supports_inline_queries".to_owned(),
            },
            // Date is the constant 0 wire discriminator, not a struct field
            Exception::IgnoreObjectField {
                object: "InaccessibleMessage".to_owned(),
                field_name: "date".to_owned(),
            },
            // Modelled as the InputRichMessageMediaContent enum; the
            // legacy checker cannot compare untagged content enums.
            Exception::IgnoreObjectField {
                object: "InputRichMessageMedia".to_owned(),
                field_name: "media".to_owned(),
            },
            // It has custom deser
            Exception::IgnoreObjectField {
                object: "PollAnswer".to_owned(),
                field_name: "voter_chat".to_owned(),
            },
            Exception::IgnoreObjectField {
                object: "PollAnswer".to_owned(),
                field_name: "user".to_owned(),
            },
            // Also a custom deser
            Exception::IgnoreObjectField {
                object: "MessageReactionUpdated".to_owned(),
                field_name: "actor_chat".to_owned(),
            },
            Exception::IgnoreObjectField {
                object: "MessageReactionUpdated".to_owned(),
                field_name: "user".to_owned(),
            },
            // Its a tag
            Exception::IgnoreObjectField {
                object: "ChatMember".to_owned(),
                field_name: "status".to_owned(),
            },
            // Schemars cannot express these custom-serde tagged block unions as
            // the named RichBlock/InputRichBlock references in Telegram's
            // schema.
            Exception::IgnoreObjectField {
                object: "RichBlockExpandableBlockQuotation".to_owned(),
                field_name: "blocks".to_owned(),
            },
            Exception::IgnoreObjectField {
                object: "InputRichBlockExpandableBlockQuotation".to_owned(),
                field_name: "blocks".to_owned(),
            },
        ]);

        // Some TBA types exist, but don't actually do anything
        exceptions
            .extend(vec![Exception::ExpandTelegramReference { reference: "InputFile".to_owned() }]);

        // These are exceptions that apply to codegen
        let mut objects_exceptions = Exceptions::new(vec![
            // Modelling-only objects with no standalone Rust struct:
            // Link is a StoryAreaType/RichText variant, InputMediaLink
            // an InputMedia variant. Absent from the legacy mirror, so
            // they surface only with the DOM IR source.
            Exception::RemoveObjectFromChecking { object: "Link".to_owned() },
            Exception::RemoveObjectFromChecking { object: "InputMediaLink".to_owned() },
            // State is a string enum with an Unknown(String) fallback;
            // the legacy oneOf checker panics on the mixed schemars
            // variants. Absent from the legacy mirror until the DOM swap.
            Exception::RemoveObjectFromChecking { object: "BotSubscriptionUpdated".to_owned() },
            // Untagged enum whose variants carry const bool fields; the
            // legacy oneOf handling panics on them. Its RichText* element
            // objects are checked individually. Absent from the mirror.
            Exception::RemoveObjectFromChecking { object: "RichText".to_owned() },
            Exception::RemoveObjectFromChecking { object: "RichBlock".to_owned() },
            Exception::RemoveObjectFromChecking { object: "InputRichBlock".to_owned() },
            // Update has custom serialization, and it probably won't be wrong
            // any time soon
            Exception::RemoveObjectFromChecking { object: "Update".to_owned() },
            // They are in a single struct
            Exception::RemoveObjectFromChecking { object: "MessageOriginUser".to_owned() },
            Exception::RemoveObjectFromChecking { object: "MessageOriginHiddenUser".to_owned() },
            Exception::RemoveObjectFromChecking { object: "MessageOriginChat".to_owned() },
            Exception::RemoveObjectFromChecking { object: "MessageOriginChannel".to_owned() },
            // They are checked in ChatMember
            Exception::RemoveObjectFromChecking { object: "ChatMemberOwner".to_owned() },
            Exception::RemoveObjectFromChecking { object: "ChatMemberAdministrator".to_owned() },
            Exception::RemoveObjectFromChecking { object: "ChatMemberMember".to_owned() },
            Exception::RemoveObjectFromChecking { object: "ChatMemberRestricted".to_owned() },
            Exception::RemoveObjectFromChecking { object: "ChatMemberLeft".to_owned() },
            Exception::RemoveObjectFromChecking { object: "ChatMemberBanned".to_owned() },
            // They are a part of ReactionType
            Exception::RemoveObjectFromChecking { object: "ReactionTypeEmoji".to_owned() },
            Exception::RemoveObjectFromChecking { object: "ReactionTypeCustomEmoji".to_owned() },
            Exception::RemoveObjectFromChecking { object: "ReactionTypePaid".to_owned() },
            // They are a part of BotCommandScope
            Exception::RemoveObjectFromChecking { object: "BotCommandScopeDefault".to_owned() },
            Exception::RemoveObjectFromChecking {
                object: "BotCommandScopeAllPrivateChats".to_owned(),
            },
            Exception::RemoveObjectFromChecking {
                object: "BotCommandScopeAllGroupChats".to_owned(),
            },
            Exception::RemoveObjectFromChecking {
                object: "BotCommandScopeAllChatAdministrators".to_owned(),
            },
            Exception::RemoveObjectFromChecking { object: "BotCommandScopeChat".to_owned() },
            Exception::RemoveObjectFromChecking {
                object: "BotCommandScopeChatAdministrators".to_owned(),
            },
            Exception::RemoveObjectFromChecking { object: "BotCommandScopeChatMember".to_owned() },
            // They are a part of MenuButton
            Exception::RemoveObjectFromChecking { object: "MenuButtonCommands".to_owned() },
            Exception::RemoveObjectFromChecking { object: "MenuButtonWebApp".to_owned() },
            Exception::RemoveObjectFromChecking { object: "MenuButtonDefault".to_owned() },
            // They are a part of RevenueWithdrawalState
            Exception::RemoveObjectFromChecking {
                object: "RevenueWithdrawalStatePending".to_owned(),
            },
            Exception::RemoveObjectFromChecking {
                object: "RevenueWithdrawalStateFailed".to_owned(),
            },
            // They are a part of TransactionPartner
            Exception::RemoveObjectFromChecking {
                object: "TransactionPartnerTelegramAds".to_owned(),
            },
            Exception::RemoveObjectFromChecking { object: "TransactionPartnerOther".to_owned() },
            // They are checked with PassportElementError, and they don't have a
            // `message` field, which PassportElementError has
            Exception::RemoveObjectFromChecking {
                object: "PassportElementErrorDataField".to_owned(),
            },
            Exception::RemoveObjectFromChecking {
                object: "PassportElementErrorFrontSide".to_owned(),
            },
            Exception::RemoveObjectFromChecking {
                object: "PassportElementErrorReverseSide".to_owned(),
            },
            Exception::RemoveObjectFromChecking { object: "PassportElementErrorSelfie".to_owned() },
            Exception::RemoveObjectFromChecking { object: "PassportElementErrorFile".to_owned() },
            Exception::RemoveObjectFromChecking { object: "PassportElementErrorFiles".to_owned() },
            Exception::RemoveObjectFromChecking {
                object: "PassportElementErrorTranslationFile".to_owned(),
            },
            Exception::RemoveObjectFromChecking {
                object: "PassportElementErrorTranslationFiles".to_owned(),
            },
            Exception::RemoveObjectFromChecking {
                object: "PassportElementErrorUnspecified".to_owned(),
            },
        ]);

        objects_exceptions.extend(vec![
            Exception::RenameCheckingObject {
                api_object_name: "ReplyKeyboardMarkup".to_owned(),
                rust_object_name: "KeyboardMarkup".to_owned(),
            },
            Exception::RenameCheckingObject {
                api_object_name: "ReplyKeyboardRemove".to_owned(),
                rust_object_name: "KeyboardRemove".to_owned(),
            },
            Exception::RenameCheckingObject {
                api_object_name: "InputTextMessageContent".to_owned(),
                rust_object_name: "InputMessageContentText".to_owned(),
            },
            Exception::RenameCheckingObject {
                api_object_name: "InputLocationMessageContent".to_owned(),
                rust_object_name: "InputMessageContentLocation".to_owned(),
            },
            Exception::RenameCheckingObject {
                api_object_name: "InputVenueMessageContent".to_owned(),
                rust_object_name: "InputMessageContentVenue".to_owned(),
            },
            Exception::RenameCheckingObject {
                api_object_name: "InputContactMessageContent".to_owned(),
                rust_object_name: "InputMessageContentContact".to_owned(),
            },
            Exception::RenameCheckingObject {
                api_object_name: "InputInvoiceMessageContent".to_owned(),
                rust_object_name: "InputMessageContentInvoice".to_owned(),
            },
        ]);

        let mut string_exceptions = String::new();

        for exception in exceptions.exceptions {
            string_exceptions = format!("{}, {string_exceptions}", exception.to_eval_rust());
        }

        let api_schema = get_api_schema();

        let mut string_check_objects = String::new();
        for object in api_schema.objects {
            if objects_exceptions.is_object_removed_from_checking(object.name.clone()) {
                continue;
            }

            let mut rust_object_name = object.name.clone();

            if let Some(renamed) = objects_exceptions.get_renamed(object.name.clone()) {
                rust_object_name = renamed
            }
            string_check_objects = format!(
                "{string_check_objects}\n    check_object(api_schema.clone(), \
                 schema_for!({rust_object_name}), \"{}\".to_owned(), &mut errors, &exceptions);",
                object.name
            )
        }

        let mut contents = format!(
            "
//! Generated by `{generator}`, do not edit by hand.

use crate::types::*;
use crate::codegen::schema_check::rust_types_check_codegen::*;
use crate::codegen::schema_check::api_schema::*;
use schemars::schema_for;

#[test]
fn test_rust_objects() {{
    let api_schema = get_api_schema();
    
    let exceptions = Exceptions::new(vec![{string_exceptions}]);
    
    let mut errors = vec![];
    
    {string_check_objects}

    if !errors.is_empty() {{
        let mut errors_string = String::new();
        for (i, error) in errors.iter().enumerate() {{
            errors_string = format!(\"{{errors_string}}\\n\\n{{}}. {{error}}\", i + 1);
        }}
        panic!(\"check schema does not match the rust types. The errors \
             are:\\n\\n{{errors_string}}\",);
    }}

    check_dom_ir_subset();
}}
"
        );

        contents.push_str(DOM_IR_SUBSET_HELPERS);
        contents = reformat(contents);
        ensure_file_contents(&codegen_path, &contents);
    }
    // ---- Mutation fixtures for historical schema-gate blind spots (#250) ----
    //
    // The legacy object checker below is retiring; these fixtures pin
    // which of its blind spots the replacement tooling must not inherit:
    // enforcement that exists is asserted to fail on mutation, and
    // blind spots are pinned explicitly as known gaps.

    fn legacy_property(required: bool, kind: Kind) -> Property {
        Property {
            name: "f".to_owned(),
            description: String::new(),
            required,
            kind: KindWrapper(kind),
        }
    }

    fn string_kind(enumeration: &[&str]) -> Kind {
        Kind::String {
            default: None,
            min_len: None,
            max_len: None,
            enumeration: enumeration.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn string_enum_alternative_loss_is_detected_when_both_present() {
        let mut errors = vec![];
        check_struct_kind(
            &string_kind(&["a"]),
            &string_kind(&["a", "b"]),
            "f".to_owned(),
            "O".to_owned(),
            &mut errors,
        );
        assert!(matches!(errors.as_slice(), [ApiCheckError::EnumsDoNotMatch { .. }]));
    }

    #[test]
    fn string_enum_empty_side_skips_comparison_pin() {
        // KNOWN GAP (#250 item 4): when either enumeration is empty the
        // legacy checker skips the comparison entirely, so losing every
        // documented alternative on the Rust side is invisible. Pinning
        // current behavior; the replacement check must flip this.
        let mut errors = vec![];
        check_struct_kind(
            &string_kind(&[]),
            &string_kind(&["a", "b"]),
            "f".to_owned(),
            "O".to_owned(),
            &mut errors,
        );
        assert!(errors.is_empty(), "gap pin: empty-side enumeration skip: {errors:?}");
    }

    #[test]
    fn integer_bounds_are_ignored_by_legacy_checker_pin() {
        // KNOWN GAP (#250 item 1): check_struct_kind compares only the
        // Kind discriminant for integers — documented min/max and
        // enumerations are never compared, so a Rust integer type too
        // narrow for the documented range passes. (The ron_check gate
        // covers methods; object fields need the replacement tooling.)
        let rust_kind = Kind::Integer {
            default: None,
            min: Some(i64::from(u8::MIN)),
            max: Some(i64::from(u8::MAX)),
            enumeration: vec![],
        };
        let api_kind =
            Kind::Integer { default: None, min: Some(0), max: Some(300), enumeration: vec![] };
        // 300 is a concrete witness in the API range but outside the Rust
        // domain.
        assert_eq!(serde_json::from_str::<i64>("300").unwrap(), 300);
        assert!(serde_json::from_str::<u8>("300").is_err());
        let mut errors = vec![];
        check_struct_kind(&rust_kind, &api_kind, "f".to_owned(), "O".to_owned(), &mut errors);
        assert!(errors.is_empty(), "gap pin: integer bounds ignored: {errors:?}");
    }

    #[test]
    fn bool_requiredness_is_skipped_but_other_kinds_are_checked_pin() {
        let exceptions = Exceptions::new(vec![]);
        let run = |rust_required: bool, api_required: bool, kind: Kind| {
            let mut errors = vec![];
            check_struct_field(
                &legacy_property(rust_required, kind.clone()),
                &legacy_property(api_required, kind),
                "f".to_owned(),
                "O".to_owned(),
                &mut errors,
                &exceptions,
            );
            errors
        };
        // KNOWN GAP (#250 item 2): Bool requiredness is never compared
        // by the legacy checker (skip_serializing_if prevalence), so a
        // required boolean becoming optional/defaulted is invisible.
        assert!(run(false, true, Kind::Bool { default: None }).is_empty(), "gap pin: bool");
        // Control: the same mismatch on a String field IS detected.
        let errors = run(false, true, string_kind(&[]));
        assert!(matches!(errors.as_slice(), [ApiCheckError::FieldIsNotOptional { .. }]));
    }

    #[test]
    fn required_bool_wire_contract_distinguishes_missing_field() {
        #[derive(Debug, serde::Deserialize, serde::Serialize)]
        struct Required {
            f: bool,
        }

        #[derive(Debug, serde::Deserialize, serde::Serialize)]
        struct Optional {
            #[serde(skip_serializing_if = "Option::is_none")]
            f: Option<bool>,
        }

        #[derive(Debug, serde::Deserialize)]
        struct Defaulted {
            #[serde(default)]
            f: bool,
        }

        assert_eq!(serde_json::to_string(&Required { f: false }).unwrap(), r#"{"f":false}"#);
        assert_eq!(serde_json::to_string(&Optional { f: None }).unwrap(), "{}");
        assert!(serde_json::from_str::<Required>("{}")
            .unwrap_err()
            .to_string()
            .contains("missing field"));
        assert_eq!(serde_json::from_str::<Optional>("{}").unwrap().f, None);
        assert!(!serde_json::from_str::<Defaulted>("{}").unwrap().f);
    }

    #[test]
    fn union_member_loss_and_change_are_ignored_by_legacy_checker_pin() {
        let reference = |name: &str| KindWrapper(Kind::Reference { reference: name.to_owned() });
        let api = Kind::AnyOf { any_of: vec![reference("Message"), reference("Other")] };
        let check = |rust: Kind| {
            let mut errors = vec![];
            check_struct_kind(&rust, &api, "f".to_owned(), "O".to_owned(), &mut errors);
            errors
        };

        assert!(check(api.clone()).is_empty());
        assert!(check(Kind::AnyOf { any_of: vec![reference("Message")] }).is_empty());
        assert!(check(Kind::AnyOf { any_of: vec![reference("Message"), reference("Different")] })
            .is_empty());
        let errors = check(Kind::Reference { reference: "Message".to_owned() });
        assert!(matches!(errors.as_slice(), [ApiCheckError::FieldTyDoesNotMatch { .. }]));
    }
}
