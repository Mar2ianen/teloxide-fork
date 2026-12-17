use serde_json::{json, Value};

fn errors(ty: Value) -> Vec<&'static str> {
    let ir = json!({
        "methods": [],
        "objects": [{
            "name": "Sample",
            "kind": "struct",
            "fields": [{"name": "value", "required": true, "type": ty}],
        }],
    });
    let (errors, _) = tba_dom_ir::validate_ir(&ir);
    errors.into_iter().map(|d| d.code).collect()
}

#[test]
fn integer_defaults_and_bounds_must_be_signed_64_bit_integers() {
    for (field, code) in [
        ("default", "E_INTEGER_DEFAULT_VALUE"),
        ("min", "E_INTEGER_BOUND_VALUE"),
        ("max", "E_INTEGER_BOUND_VALUE"),
    ] {
        for bad in [json!(false), json!("1"), json!(1.5), json!(i64::MAX as u64 + 1)] {
            let mut ty = json!({"kind":"integer"});
            ty[field] = bad.clone();
            assert_eq!(errors(ty), [code], "{field}={bad}");
        }
    }
    assert!(errors(json!({"kind":"integer","min":i64::MIN,"max":i64::MAX,"default":0})).is_empty());
    assert!(errors(json!({"kind":"integer","min":null,"max":null,"default":null})).is_empty());
}

#[test]
fn integer_enum_requires_integer_elements() {
    for bad in [json!("1"), json!([1, "2"]), json!([1, null]), json!([1, 1.5])] {
        assert_eq!(
            errors(json!({"kind":"integer","one_of":bad})),
            ["E_INTEGER_ENUM_VALUE"],
            "{bad}"
        );
    }
    assert!(errors(json!({"kind":"integer","one_of":[i64::MIN,0,i64::MAX]})).is_empty());
    assert!(errors(json!({"kind":"integer","one_of":[]})).is_empty());
}
