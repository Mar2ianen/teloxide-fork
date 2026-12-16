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
fn rejects_string_const_outside_nonempty_enum() {
    assert_eq!(
        errors(json!({"kind":"string", "const":"creator", "one_of":["member"]})),
        ["E_STRING_CONST_NOT_IN_ENUM"]
    );
    assert!(errors(json!({"kind":"string", "const":"creator", "one_of":["creator"]})).is_empty());
    assert!(errors(json!({"kind":"string", "const":"creator", "one_of":[]})).is_empty());
}

#[test]
fn rejects_invalid_length_bounds_instead_of_treating_them_as_missing() {
    for bound in ["min_len", "max_len"] {
        for invalid in [json!(-1), json!(1.5), json!("1")] {
            let mut ty = json!({"kind":"string", "one_of":[]});
            ty[bound] = invalid;
            assert_eq!(errors(ty), ["E_STRING_LENGTH_BOUND"]);
        }
    }
}

#[test]
fn reported_lengths_without_documented_units_do_not_reject_literals() {
    // Astral scalar is one Unicode scalar, two UTF-16 code units, four UTF-8 bytes.
    // These different contracts cannot be determined from min_len/max_len alone.
    for n in [1, 2, 4] {
        assert!(errors(json!({
            "kind":"string", "const":"😀", "one_of":["😀"], "min_len":n, "max_len":n
        }))
        .is_empty());
    }
}
