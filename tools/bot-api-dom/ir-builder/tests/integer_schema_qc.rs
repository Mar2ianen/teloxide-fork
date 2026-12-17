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

#[test]
fn integer_constraints_agree_with_literals_defaults_and_choices() {
    for (node, code) in [
        (json!({"const":"0"}), "E_INTEGER_CONST_VALUE"),
        (json!({"const":0,"default":0}), "E_INTEGER_CONST_AND_DEFAULT"),
        (json!({"const":-1,"min":0}), "E_INTEGER_CONST_OUT_OF_RANGE"),
        (json!({"default":3,"max":2}), "E_INTEGER_DEFAULT_OUT_OF_RANGE"),
        (json!({"one_of":[2],"max":1}), "E_ENUM_OUT_OF_RANGE"),
        (json!({"const":2,"one_of":[1,3]}), "E_INTEGER_CONST_NOT_IN_ENUM"),
        (json!({"default":2,"one_of":[1,3]}), "E_INTEGER_DEFAULT_NOT_IN_ENUM"),
    ] {
        let mut ty = node;
        ty["kind"] = json!("integer");
        assert_eq!(errors(ty.clone()), [code], "{ty}");
    }
    for node in [
        json!({"const":0,"min":0,"max":0,"one_of":[0]}),
        json!({"default":-1,"max":-1,"one_of":[-1]}),
        json!({"const":null,"default":null,"one_of":[]}),
    ] {
        let mut ty = node;
        ty["kind"] = json!("integer");
        assert!(errors(ty.clone()).is_empty(), "{ty}");
    }
}

#[test]
fn integer_conflict_is_checked_in_nested_array_alternatives() {
    assert_eq!(
        errors(json!({"kind":"array","items":{"kind":"or","items":[
            {"kind":"bool"},
            {"kind":"integer","max":10,"default":11}
        ]}})),
        ["E_INTEGER_DEFAULT_OUT_OF_RANGE"]
    );
}
