# Types, serialization, transport and rich content

## Types and Serde

New public Telegram types normally implement `Clone`, `Debug`, `PartialEq`, `Serialize`, `Deserialize` and `schemars::JsonSchema` under `cfg(test)`. Derive `Eq` and `Hash` where truthful and supported. Never ignore semantically meaningful fields merely to satisfy equality bounds. Prefer existing dedicated ID newtypes.

Use the exact Telegram discriminator, explicit variants, documented field ownership and existing forward-compatibility contracts. Test each variant, field-order independence, malformed/ambiguous cases, duplicate keys, missing discriminators, unknown fields, numeric bounds, fallback and serialization. Document intentional rejection or loss. Public behavior changes require authorization, changelog and historical analysis.

Custom Serde code is high risk. Use the existing parser and its public APIs; do not implement a general-purpose JSON parser, lexer or replacement serializer without separate explicit authorization. Keep transport format and internal persistence format distinct. If raw payload retention is promised, test byte preservation through applicable storage boundaries, including JSON normalization. Do not log raw private payloads or leak their contents via nested error formatting.

Known upstream dependency limitations (including Serde buffering and arbitrary-precision features) require reproducible baseline comparison and exact documented scope. They do not authorize a subsystem rewrite. Feature unification can change downstream behavior; test relevant combinations without disabling user features to mask problems.

## Multipart and InputFile

Local files, bytes and nested `InputFile` values require correct multipart transport. Every serialized `attach://<id>` must correspond to exactly one intended multipart part named `<id>`, and every part must be referenced by exactly one intended attachment. Trace main media, thumbnails, covers, live-photo pairs, stickers, arrays, variants, optional nested fields and rich-message blocks. Test both immutable and mutable traversal where both exist. Callback counts are insufficient: test actual wire mapping when request shapes reach `reqwest::multipart::Form`.

## Renderer and rich content

Preserve supported Telegram semantics. For new rich entities/nodes implement supported target formats, optional attribute present/absent cases, legal nesting, escaping of text/attributes and explicit documented lossy fallback. HTML and MarkdownV2 cannot represent all wire semantics; do not claim exact conversion where impossible. Keep presentation helpers separate from the API model; types must remain usable without a renderer.

## Formal boundary and compatibility

Prove pure dispatch, ownership, offset and other changed semantic rules using the source-linked verification workflow. Keep external effects and Serde/parser assumptions visible; proofs of pure policy do not prove the entire transport. Historical comparisons cover typed classification, getters, emitted JSON, error categories, actual multipart relations and rendering. See [verification](verification.md) and [compatibility](compatibility.md).
