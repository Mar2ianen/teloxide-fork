# Update listeners: polling and webhooks

Inherit root and framework instructions. Read core `src/net` and `src/types` rules for changes crossing the wire boundary.

- Own update acquisition and listener lifecycle, including polling offset progression, webhook acknowledgement, cancellation and shutdown. Consume canonical core decoding and error categories; do not reparse or reinterpret malformed updates in a competing decoder.
- Advance polling offset only with a trustworthy outcome under the existing contract; a corrupt item must not silently acknowledge unrelated updates. Distinguish recoverable malformed payloads with known IDs from ambiguous IDs and transport failures. Document whether payloads are durably retained or dropped.
- Preserve webhook authentication/secret validation, response status/ack semantics and supported feature combinations. Bound queues, body sizes and backpressure; avoid hidden retry loops or unintended task leaks.
- Test batches with valid and invalid entries, ordering, offset progression, retry/backoff, duplicate/ambiguous IDs, webhook failure/ack paths, cancellation and listener-to-dispatcher behavior using existing test facilities.
- Prove changed pure offset/ack/recovery and lifecycle transition policy in Lean; external Telegram replay and transport behavior require integration tests and explicit assumptions.

- Identify received, decoded, accepted, handled, durably retained and acknowledged boundaries separately. Test crash/cancellation between the affected transitions and Telegram redelivery where relevant. Do not advertise exactly-once processing when external acknowledgements and application effects are not atomic; do not change the existing acknowledgement boundary without review.
