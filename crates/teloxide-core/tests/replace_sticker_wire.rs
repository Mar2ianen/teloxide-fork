mod support;

use std::{collections::BTreeMap, io::Write, net::TcpListener, thread};

use serde_json::{json, Value};
use teloxide_core::{
    outbound::{OutboundQueue, OutboundSettings},
    requests::{Request, Requester},
    types::{InputFile, InputSticker, StickerFormat, True, UserId},
    Bot,
};

fn mock_replace() -> (Bot, thread::JoinHandle<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let server = thread::spawn(move || {
        let (mut peer, _) = listener.accept().unwrap();
        let request = support::read_http_request(&mut peer);
        let reply = r#"{"ok":true,"result":true}"#;
        write!(
            peer,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
             {}\r\nConnection: close\r\n\r\n{reply}",
            reply.len()
        )
        .unwrap();
        request
    });
    (Bot::new("123:offline").set_api_url(url), server)
}

fn split_at_marker<'a>(input: &'a [u8], marker: &[u8]) -> (&'a [u8], &'a [u8]) {
    let index = input.windows(marker.len()).position(|window| window == marker).unwrap();
    (&input[..index], &input[index + marker.len()..])
}

fn parse_replacement_request(request: &[u8]) -> BTreeMap<&str, &[u8]> {
    let (headers, mut body) = split_at_marker(request, b"\r\n\r\n");
    let headers = std::str::from_utf8(headers).unwrap();
    assert!(headers
        .lines()
        .next()
        .unwrap()
        .eq_ignore_ascii_case("POST /bot123:offline/replaceStickerInSet HTTP/1.1"));
    let boundary = headers
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find_map(|(key, value)| {
            key.eq_ignore_ascii_case("content-type")
                .then(|| value.trim().strip_prefix("multipart/form-data; boundary=").unwrap())
        })
        .unwrap();
    let opening = format!("--{boundary}\r\n");
    let closing_or_next = format!("\r\n--{boundary}");
    body = body.strip_prefix(opening.as_bytes()).unwrap();

    let mut parts = BTreeMap::new();
    loop {
        let (headers, rest) = split_at_marker(body, b"\r\n\r\n");
        let (bytes, after) = split_at_marker(rest, closing_or_next.as_bytes());
        let name = std::str::from_utf8(headers)
            .unwrap()
            .split("; ")
            .find_map(|field| field.strip_prefix("name=\""))
            .and_then(|field| field.split_once('"').map(|(name, _)| name))
            .unwrap();
        assert!(parts.insert(name, bytes).is_none());
        if after == b"--\r\n" {
            return parts;
        }
        body = after.strip_prefix(b"\r\n").unwrap();
    }
}

fn input(sticker: InputFile) -> InputSticker {
    InputSticker {
        sticker,
        format: StickerFormat::Static,
        emoji_list: vec!["🙂".to_owned()],
        mask_position: None,
        keywords: vec![],
    }
}

fn sticker_part(parts: &BTreeMap<&str, &[u8]>) -> Value {
    assert_eq!(parts["user_id"], b"1");
    assert_eq!(parts["name"], b"fixture_by_fixture_bot");
    assert_eq!(parts["old_sticker"], b"old-file-id");
    let sticker: Value = serde_json::from_slice(parts["sticker"]).unwrap();
    assert_eq!(sticker["format"], "static");
    assert_eq!(sticker["emoji_list"], json!(["🙂"]));
    sticker
}

#[tokio::test]
async fn local_replacement_uploads_exact_binary_attachment_in_both_send_modes() {
    const BYTES: &[u8] = b"fixture\0\xff\xfe\r\nbinary\r\n";

    for by_ref in [false, true] {
        let (bot, server) = mock_replace();
        let request = bot.replace_sticker_in_set(
            UserId(1),
            "fixture_by_fixture_bot",
            "old-file-id",
            input(InputFile::memory(BYTES).file_name("sticker.webp")),
        );
        let response = if by_ref { request.send_ref().await } else { request.await };
        assert_eq!(response.unwrap(), True);
        let request = server.join().unwrap();
        let parts = parse_replacement_request(&request);
        let sticker = sticker_part(&parts);
        let attach = sticker["sticker"].as_str().unwrap().strip_prefix("attach://").unwrap();
        assert_eq!(parts.len(), 5);
        assert_eq!(parts[attach], BYTES);
    }
}

#[tokio::test]
async fn replacement_by_file_id_keeps_id_and_has_no_attachment_through_outbound() {
    let (bot, server) = mock_replace();
    let queue = OutboundQueue::new_spawn(OutboundSettings::default()).unwrap();
    let bot = bot.outbound(queue);
    let response = bot
        .replace_sticker_in_set(
            UserId(1),
            "fixture_by_fixture_bot",
            "old-file-id",
            input(InputFile::file_id("new-file-id".into())),
        )
        .await
        .unwrap();
    assert_eq!(response, True);
    let request = server.join().unwrap();
    let parts = parse_replacement_request(&request);
    assert_eq!(parts.len(), 4);
    assert_eq!(sticker_part(&parts)["sticker"], "new-file-id");
}
