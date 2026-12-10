//! Negative controls over the golden IR (teloxide-fork #250 counterexamples,
//! carried into the new DOM lane). Every mutation must fail the *semantic*
//! checker with its specific diagnostic — never compilation or formatting.

use serde_json::Value;
use tba_dom_ir::{diff_against_golden, validate_ir};

fn golden() -> Value {
    let text = include_str!("../../expected-ir.json");
    serde_json::from_str(text).expect("golden IR parses")
}

fn object_mut<'a>(ir: &'a mut Value, name: &str) -> &'a mut Value {
    ir["objects"].as_array_mut().unwrap().iter_mut().find(|o| o["name"] == name).unwrap()
}

fn field_mut<'a>(object: &'a mut Value, name: &str) -> &'a mut Value {
    object["fields"].as_array_mut().unwrap().iter_mut().find(|f| f["name"] == name).unwrap()
}

fn codes(ir: &Value) -> Vec<String> {
    let (errors, _warnings) = validate_ir(ir);
    let mut all: Vec<String> = errors.iter().map(|d| d.code.to_string()).collect();
    for d in diff_against_golden(ir, &golden()) {
        all.push(d.code.to_string());
    }
    all
}

fn drift_paths(ir: &Value) -> Vec<String> {
    diff_against_golden(ir, &golden()).iter().map(|d| format!("{} {}", d.code, d.path)).collect()
}

#[test]
fn delete_required_field_fails() {
    let mut ir = golden();
    let fields = object_mut(&mut ir, "BotFullInfo")["fields"].as_array_mut().unwrap();
    fields.retain(|f| f["name"] != "is_bot");
    let c = codes(&ir);
    assert!(c.contains(&"E_IR_DRIFT".to_string()), "{c:?}");
    assert!(
        drift_paths(&ir).iter().any(|p| p.contains("BotFullInfo") || p.contains("/objects/")),
        "{:?}",
        drift_paths(&ir)
    );
}

#[test]
fn delete_optional_field_fails() {
    let mut ir = golden();
    let fields = object_mut(&mut ir, "User")["fields"].as_array_mut().unwrap();
    fields.retain(|f| f["name"] != "is_premium");
    assert!(codes(&ir).contains(&"E_IR_DRIFT".to_string()));
}

#[test]
fn narrowed_integer_range_fails() {
    // getUpdates.limit is documented as integer 1-100, default 100.
    // Shrink the documented max by one.
    let mut ir = golden();
    let method = ir["methods"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|m| m["name"] == "getUpdates")
        .unwrap();
    let arg =
        method["args"].as_array_mut().unwrap().iter_mut().find(|a| a["name"] == "limit").unwrap();
    assert_eq!(arg["type"]["kind"], "integer");
    assert_eq!(arg["type"]["max"], Value::from(100), "precondition");
    arg["type"]["max"] = Value::from(99);
    assert!(codes(&ir).contains(&"E_IR_DRIFT".to_string()));
}

#[test]
fn flipped_requiredness_fails() {
    let mut ir = golden();
    let user = object_mut(&mut ir, "User");
    let first = user["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|x| x["name"] == "first_name")
        .unwrap();
    first["required"] = Value::Bool(!first["required"].as_bool().unwrap());
    assert!(codes(&ir).contains(&"E_IR_DRIFT".to_string()));
}

#[test]
fn literal_true_replaced_by_plain_bool_fails() {
    let mut ir = golden();
    let obj = object_mut(&mut ir, "BotFullInfo");
    let f = field_mut(obj, "is_bot");
    assert_eq!(f["type"]["const"], Value::Bool(true), "precondition");
    f["type"] = serde_json::json!({"kind": "bool"});
    assert!(codes(&ir).contains(&"E_IR_DRIFT".to_string()));
}

#[test]
fn deleted_enum_branch_fails() {
    let mut ir = golden();
    let method = ir["methods"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|m| m["name"] == "setMySettings")
        .unwrap();
    let arg = method["args"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|a| a["name"] == "inline_feedback_share_denominator")
        .unwrap();
    let one_of = arg["type"]["one_of"].as_array_mut().unwrap();
    assert!(one_of.len() > 1, "precondition: enum has branches");
    one_of.pop();
    assert!(codes(&ir).contains(&"E_IR_DRIFT".to_string()));
}

#[test]
fn broken_reference_fails_with_reference_code() {
    let mut ir = golden();
    let method =
        ir["methods"].as_array_mut().unwrap().iter_mut().find(|m| m["name"] == "getMe").unwrap();
    method["return_type"]["name"] = Value::String("BotFullInfoMissing".into());
    let c = codes(&ir);
    assert!(c.contains(&"E_UNRESOLVED_REFERENCE".to_string()), "{c:?}");
    assert!(c.contains(&"E_IR_DRIFT".to_string()));
}

#[test]
fn bool_const_and_default_together_fail() {
    let mut ir = golden();
    let obj = object_mut(&mut ir, "BotFullInfo");
    let f = field_mut(obj, "is_bot");
    f["type"]["default"] = Value::Bool(true);
    let c = codes(&ir);
    assert!(c.contains(&"E_BOOL_AMBIGUOUS".to_string()), "{c:?}");
}

#[test]
fn duplicate_field_fails() {
    let mut ir = golden();
    let obj = object_mut(&mut ir, "User");
    let first = obj["fields"].as_array().unwrap()[0].clone();
    obj["fields"].as_array_mut().unwrap().push(first);
    let c = codes(&ir);
    assert!(c.contains(&"E_DUPLICATE_NAME".to_string()), "{c:?}");
}

#[test]
fn golden_itself_is_valid() {
    let ir = golden();
    let (errors, warnings) = validate_ir(&ir);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(warnings.len(), 10, "pinned unsupported forms: {warnings:?}");
    assert!(diff_against_golden(&ir, &golden()).is_empty());
}
