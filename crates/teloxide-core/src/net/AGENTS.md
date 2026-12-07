# HTTP transport and response decoding

Inherit root and core instructions. Read sibling `types` instructions when changing the response decoder and the [wire runbook](../../../../docs/development/wire.md).

- Own HTTP request/response transport, Telegram envelope interpretation, network error translation and downloads. Consume canonical request types and codecs; do not create a second Telegram type model or general-purpose parser.
- Preserve TLS/backend features, cancellation, timeout, streaming and request semantics. Bound resources before allocating; avoid materializing or copying entire responses unnecessarily. Do not add application retries here.
- Classify protocol, API, decoding and transport failures without leaking payloads, bot tokens, signed URLs or nested sensitive errors. Preserve useful sanitized diagnostics.
- If isolating malformed polling updates is authorized, only use a trustworthy unique update ID; never launder duplicate fields into valid typed data or silently skip an ambiguous identifier. Coordinate offset and acknowledgement policy with `teloxide/src/update_listeners`.
- Test raw HTTP bodies, status/envelope handling, malformed input, streaming/size bounds, cancellation and errors, plus downstream compatibility with supported features. Do not substitute only a serialized `Value` fixture for cases where raw JSON matters.
- Prove changed pure response classification or ID/recovery policy in Lean; network and external parser effects require explicit integration evidence and documented proof boundaries.

- Use scripted transport faults to distinguish a definite server rejection from loss of the response after a possible committed operation. A timeout is not proof of no side effect. Ensure the real caller sees the existing error category and no unauthorized automatic retry. Test actual request count and body/response limits.
