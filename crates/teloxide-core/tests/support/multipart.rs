pub fn raw_parts(body: &[u8], boundary: &str) -> Vec<(String, String, Vec<u8>)> {
    // Byte-level framing: split on the delimiter bytes, then remove
    // exactly one framing CRLF after the delimiter and one before the
    // next delimiter. Part bodies are never decoded as text, so binary
    // payloads (including contents ending in CRLF or `--`) survive
    // exactly; only the ASCII header block is interpreted.
    let delimiter = format!("--{boundary}").into_bytes();
    let mut segments: Vec<&[u8]> = Vec::new();
    let mut start = 0;
    while let Some(pos) =
        body[start..].windows(delimiter.len()).position(|window| window == delimiter.as_slice())
    {
        segments.push(&body[start..start + pos]);
        start += pos + delimiter.len();
    }
    segments.push(&body[start..]);

    let mut parts = Vec::new();
    for segment in segments.iter().skip(1) {
        // The closing delimiter is followed by `--`.
        if segment.starts_with(b"--") {
            break;
        }
        let segment = segment.strip_prefix(b"\r\n").expect("framing CRLF after delimiter");
        let segment = segment.strip_suffix(b"\r\n").expect("framing CRLF before next delimiter");
        let header_end =
            segment.windows(4).position(|window| window == b"\r\n\r\n").expect("multipart headers");
        let headers = std::str::from_utf8(&segment[..header_end]).expect("ASCII headers");
        let field = |key: &str| {
            headers
                .split("; ")
                .find_map(|item| {
                    item.strip_prefix(key).and_then(|v| v.strip_suffix('"')).map(str::to_owned)
                })
                .unwrap_or_default()
        };
        parts.push((field("name=\""), field("filename=\""), segment[header_end + 4..].to_vec()));
    }
    parts
}
