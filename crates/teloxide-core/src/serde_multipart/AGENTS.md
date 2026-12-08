# Multipart encoding

Inherit root and core instructions. Follow the [wire runbook](../../../../docs/development/wire.md).

- Own wire mapping between serialized `attach://` references and actual multipart file parts, not a second media/type model. Use canonical `InputFile` traversal and reqwest multipart facilities.
- Preserve the attachment reference/part invariant from the wire runbook: exactly one intended part per reference and no orphan parts. Cover nested options, arrays, variants, main media, thumbnails, covers, stickers and paired live-photo files.
- Preserve file names, MIME semantics, remote references and streaming behavior where promised. Do not eagerly buffer file content or clone large bodies without an authorized reason.
- Test actual multipart bodies and reference correspondence, both immutable/mutable traversal where available, repeated/optional attachments, missing parts, error paths and cancellation. Callback counts or JSON alone are insufficient evidence.
- Prove changed pure attachment ownership/traversal policy in Lean. Test the transport boundary separately; no claim that a mapping proof establishes network delivery.
