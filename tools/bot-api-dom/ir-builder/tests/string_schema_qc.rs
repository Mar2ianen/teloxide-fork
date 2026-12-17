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

#[test]
fn string_default_must_have_a_string_wire_type() {
    for default in [json!(true), json!(1), json!(1.5), json!(["x"]), json!({"value":"x"})] {
        assert_eq!(
            errors(json!({"kind":"string", "default":default})),
            ["E_STRING_DEFAULT_VALUE"],
            "{default}"
        );
    }
    for default in [json!(""), json!("0"), json!("false"), json!("😀"), Value::Null] {
        assert!(errors(json!({"kind":"string", "default":default})).is_empty(), "{default}");
    }
}

#[test]
fn unitless_unicode_length_requires_at_least_one_count_to_fit_each_value() {
    // The expected lengths are specified independently of the validator.
    // In particular, 3 lies between the shortest and longest measurements
    // of 😀 but is not a possible count in any supported unit.
    for (text, possible_lengths) in [("abc", [3, 3, 3]), ("éé", [2, 2, 4]), ("😀", [1, 2, 4])] {
        for n in 0..=5 {
            for (slot, code) in [
                ("const", "E_STRING_CONST_OUT_OF_RANGE"),
                ("default", "E_STRING_DEFAULT_OUT_OF_RANGE"),
                ("one_of", "E_STRING_ENUM_OUT_OF_RANGE"),
            ] {
                let mut ty = json!({"kind":"string", "min_len":n, "max_len":n});
                ty[slot] = if slot == "one_of" { json!([text]) } else { json!(text) };
                let expected = if possible_lengths.contains(&n) { vec![] } else { vec![code] };
                assert_eq!(errors(ty), expected, "{text:?} {slot} {n}");
            }
        }
    }
}

#[test]
fn string_enum_entries_must_be_strings() {
    for values in [json!("member"), json!(null), json!(["member", 7]), json!([null])] {
        assert_eq!(
            errors(json!({"kind":"string", "one_of":values})),
            ["E_STRING_ENUM_VALUE"],
            "{values}"
        );
    }
    for values in [json!([]), json!(["", "0", "🙂"])] {
        assert!(errors(json!({"kind":"string", "one_of":values})).is_empty(), "{values}");
    }
}

#[test]
fn string_default_must_belong_to_nonempty_enum() {
    assert_eq!(
        errors(json!({"kind":"string", "default":"owner", "one_of":["member"]})),
        ["E_STRING_DEFAULT_NOT_IN_ENUM"]
    );
    for choices in [json!([]), json!(["member", "owner"])] {
        assert!(
            errors(json!({"kind":"string", "default":"owner", "one_of":choices})).is_empty(),
            "{choices}"
        );
    }
}
