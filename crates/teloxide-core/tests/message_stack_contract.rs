use teloxide_core::types::{Message, MessageKind};

#[test]
fn message_deserialize_grows_stack_for_deep_reply_chains() {
    // Regression guard for #326 measurements: pre-fix, an ordinary
    // message needed ~0.9 MiB of stack in debug builds and nested
    // reply chains overflowed the default 8 MiB thread stack at
    // depth ~10 (debug). Conversions now grow the stack via
    // `stacker`, so fixtures decode, walk, and drop on a 512 KiB
    // thread (pre-fix ordinary alone needed ~0.9 MiB).
    fn nested(depth: usize) -> String {
        let mut inner = r#"{"message_id":1,"date":1700000000,"chat":{"id":1,"type":"private","first_name":"A"},"from":{"id":1,"is_bot":false,"first_name":"A"},"text":"level-0"}"#.to_owned();
        for level in 1..=depth {
            inner = format!(
                r#"{{"message_id":{},"date":1700000000,"chat":{{"id":1,"type":"private","first_name":"A"}},"from":{{"id":1,"is_bot":false,"first_name":"A"}},"reply_to_message":{inner},"text":"level-{level}"}}"#,
                level + 1
            );
        }
        inner
    }

    fn run_on_small_stack<T: Send + 'static>(
        json: String,
        check: impl FnOnce(&Message) -> T + Send + 'static,
    ) -> T {
        std::thread::Builder::new()
            .stack_size(512 * 1024)
            .spawn(move || {
                let message: Message = serde_json::from_str(&json).unwrap();
                let checked = check(&message);
                // Drop on the constrained stack, not the test thread:
                // recursive drop of deep reply chains is part of the
                // measured surface.
                drop(message);
                checked
            })
            .unwrap()
            .join()
            .unwrap()
    }

    // Ordinary + deep reply chain: complete depth and every
    // distinct per-level payload must survive (not just outer id).
    for depth in [0_usize, 30] {
        let walked = run_on_small_stack(nested(depth), |message| {
            let mut levels = Vec::new();
            let mut current = Some(message);
            while let Some(m) = current {
                levels.push((m.id.0, m.text().unwrap_or_default().to_owned()));
                current = m.reply_to_message();
            }
            levels
        });
        let expected: Vec<(i32, String)> =
            (0..=depth).rev().map(|level| (level as i32 + 1, format!("level-{level}"))).collect();
        assert_eq!(walked, expected, "depth {depth}");
    }

    // Service variant (pinned) on the small stack.
    let pinned = r#"{"message_id":9,"date":1700000000,"chat":{"id":1,"type":"private","first_name":"A"},"from":{"id":1,"is_bot":false,"first_name":"A"},"pinned_message":{"message_id":3,"date":1700000000,"chat":{"id":1,"type":"private","first_name":"A"},"from":{"id":1,"is_bot":false,"first_name":"A"},"text":"pinned"}}"#;
    let is_pinned = run_on_small_stack(pinned.to_owned(), |message| {
        matches!(message.kind, MessageKind::Pinned(_))
    });
    assert!(is_pinned);

    // Media variant (photo) on the small stack.
    let photo = r#"{"message_id":5,"date":1700000000,"chat":{"id":1,"type":"private","first_name":"A"},"from":{"id":1,"is_bot":false,"first_name":"A"},"photo":[{"file_id":"f","file_unique_id":"u","width":10,"height":20,"file_size":123}]}"#;
    let has_photo = run_on_small_stack(photo.to_owned(), |message| message.photo().is_some());
    assert!(has_photo);
}
