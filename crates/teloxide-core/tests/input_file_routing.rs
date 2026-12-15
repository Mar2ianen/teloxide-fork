use teloxide_core::{
    payloads::{SendDocument, SendDocumentSetters},
    requests::MultipartPayload,
    types::{ChatId, InputFile},
};

#[test]
fn public_file_traversal_and_wire_routing_keep_all_source_categories() {
    for (name, input, upload) in [
        ("path", InputFile::file("fixture.txt"), true),
        ("memory", InputFile::memory(&b"fixture"[..]), true),
        ("reader", InputFile::read(&b"fixture"[..]), true),
        (
            "https://example.com/fixture",
            InputFile::url("https://example.com/fixture".parse().unwrap()),
            false,
        ),
        ("fixture_id", InputFile::file_id("fixture_id".to_owned().into()), false),
    ] {
        let payload = SendDocument::new(input).chat_id(ChatId(7));
        let wire = serde_json::to_value(&payload).unwrap();
        let value = wire["document"].as_str().unwrap();
        let mut files = Vec::new();
        payload.copy_files(&mut |file| files.push(file));
        assert_eq!(files.len(), 1, "{name}");
        let mut moved = payload.clone();
        let mut moved_files = Vec::new();
        moved.move_files(&mut |file| moved_files.push(file));
        assert_eq!(moved_files.len(), 1, "{name}");
        let mut attachments = Vec::new();
        payload.copy_attachments(&mut |file| attachments.push(file));
        assert_eq!(attachments.len(), usize::from(upload), "{name}");
        let mut attachments_moved = Vec::new();
        let mut payload = payload.clone();
        payload.move_attachments(&mut |file| attachments_moved.push(file));
        assert_eq!(attachments, attachments_moved, "{name}");
        if !upload {
            assert_eq!(serde_json::to_value(&payload).unwrap()["document"], value, "{name}");
        }
        if upload {
            assert!(value.starts_with("attach://"), "{name}");
        } else {
            assert_eq!(value, name);
        }
        assert_eq!(serde_json::to_value(&files[0]).unwrap(), value, "{name}");
        assert_eq!(serde_json::to_value(&moved_files[0]).unwrap(), value, "{name}");
    }
}
