use teloxide_storage::v2::{Scope, ScopedKey, StorageError};

#[test]
fn scoped_keys_preserve_utf8_bytes_and_namespace() {
    let scope = Scope::new("reference:v1").unwrap();
    for value in [" leading and trailing ", "é", "e\u{301}", "a\u{200d}b", "a\u{2028}b"] {
        let key = ScopedKey::new(scope.clone(), value).unwrap();
        assert_eq!(key.scope(), &scope);
        assert_eq!(key.key(), value);
    }
    assert_ne!(
        ScopedKey::new(scope.clone(), "é").unwrap(),
        ScopedKey::new(scope, "e\u{301}").unwrap(),
    );
}

#[test]
fn scoped_keys_count_utf8_bytes_and_reject_cc_anywhere() {
    let scope = Scope::new("reference").unwrap();
    // 2 + 3 + 4 + 503 = 512 UTF-8 bytes.
    let boundary = format!("é€🦀{}", "x".repeat(503));
    assert_eq!(ScopedKey::new(scope.clone(), &boundary).unwrap().key(), boundary);
    assert!(matches!(
        ScopedKey::new(scope.clone(), format!("{boundary}x")),
        Err(StorageError::InvalidKey)
    ));
    assert!(matches!(ScopedKey::new(scope.clone(), ""), Err(StorageError::InvalidKey)));

    // C0, DEL, and C1 independently pin Unicode General_Category=Cc,
    // without reusing the production char::is_control predicate.
    for scalar in (0x00..=0x1f).chain(0x7f..=0x9f) {
        let control = char::from_u32(scalar).unwrap();
        for candidate in [format!("{control}x"), format!("x{control}y"), format!("x{control}")] {
            assert!(
                matches!(ScopedKey::new(scope.clone(), candidate), Err(StorageError::InvalidKey)),
                "control U+{scalar:04X} must be rejected at every position"
            );
        }
    }
    for value in ["a b", "a~b", "a\u{a0}b"] {
        assert_eq!(ScopedKey::new(scope.clone(), value).unwrap().key(), value);
    }
}
