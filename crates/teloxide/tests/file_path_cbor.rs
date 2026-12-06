#![cfg(feature = "cbor-serializer")]

use serde_cbor::Value;
use teloxide::types::File;

#[test]
fn native_cbor_preserves_omitted_and_explicit_file_paths() {
    for expected in [None, Some(""), Some("/var/lib/bot-api/file.webp")] {
        let mut fields = [
            (Value::Text("file_id".to_owned()), Value::Text("file".to_owned())),
            (Value::Text("file_unique_id".to_owned()), Value::Text("unique".to_owned())),
            (Value::Text("file_size".to_owned()), Value::Integer(42)),
        ]
        .into_iter()
        .collect::<std::collections::BTreeMap<_, _>>();
        if let Some(path) = expected {
            fields.insert(Value::Text("file_path".to_owned()), Value::Text(path.to_owned()));
        }
        let fixture = Value::Map(fields);
        let input = serde_cbor::to_vec(&fixture).unwrap();
        let decoded: File = serde_cbor::from_slice(&input).unwrap();
        assert_eq!(decoded.path.as_deref(), expected);
        let output: Value = serde_cbor::from_slice(&serde_cbor::to_vec(&decoded).unwrap()).unwrap();
        assert_eq!(output, fixture);
    }
}
