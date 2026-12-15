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

/// #326 measurement report (not a gate): prints `size_of` for the
/// decode-stack-relevant types so layout drift is visible in reviews.
/// Run explicitly:
/// `cargo test -p teloxide-core --test message_stack_contract -- --ignored
/// --nocapture`
///
/// Measured 2026-12-15 (release, Ryzen AI 9 H 365): Message 9,768 B,
/// MessageKind 8,928 B, MediaKind 3,968 B, Update 9,784 B. The
/// historical clippy large-frame estimate (~600 KB at
/// `message.rs:306`) is a summed-temporaries estimate, not measured
/// peak stack; actual peak is bounded by the `stacker` growth already
/// integrated (see the 512 KiB-thread test above). Per BC-021-25, no
/// public boxing is justified by these sizes alone.
#[test]
#[ignore = "measurement report for #326; run explicitly"]
fn message_type_sizes_report() {
    use teloxide_core::types::{
        MediaKind, MessageCommon, UnknownMessageContent, Update, UpdateKind,
    };
    eprintln!(
        "message_stack_sizes,Message={},MessageKind={},MediaKind={},MessageCommon={},Update={},\
         UpdateKind={},UnknownMessageContent={}",
        size_of::<Message>(),
        size_of::<MessageKind>(),
        size_of::<MediaKind>(),
        size_of::<MessageCommon>(),
        size_of::<Update>(),
        size_of::<UpdateKind>(),
        size_of::<UnknownMessageContent>(),
    );
}
