# HUNT — renderer residuals + serde plain-Value dispatch residuals

Read-only bug hunt at HEAD `d00ee292` (worktree `teloxide-audit-wt`),
after the B8-D28 / B8-D32 / B8-D34 renderer fixes and the B1-D02 fixes in
`rich_message.rs` / `input_message_content.rs`. No tree code was edited.
Outputs below were verified with an external scratch probe binary
(path dependencies on the worktree crates, created outside the tree and
removed afterwards); existing suites: `teloxide-renderer` 58 passed,
`teloxide-core --lib types::` 465 passed / 1 ignored.

Confidence: **High** = probe-verified bytes + code site; **Medium** =
code-verified, Telegram-parser behaviour or exploitability uncertain;
**Low** = depends on unmodelled external (Telegram) parser behaviour.
Telegram spec baseline used: `docs/audit/candidates.md:1161` (MarkdownV2
destination: `)` and `\` must be escaped; code/pre: only `` ` `` and `\`
escaped; HTML: `&quot;` is a supported entity).

## Surface 1 — renderer

### R01 — B8-D33 residual: raw space/control/`(` in standalone Markdown destinations

- Sites: `crates/teloxide-renderer/src/markdown/link_destination_policy.rs:2-4`
  (escapes only `` ` ``, `)`, `\`); `markdown.rs:84-96` (`link`),
  `markdown.rs:169-173` (`escape_link_url`).
- Probe: `link("https://e.com/a b","t")` → `[t](https://e.com/a b)`;
  `\n`, `\r`, `\t`, `\x01`, `\x7f`, `(` likewise pass verbatim inside `(…)`.
  `)` and `\` are correctly escaped (`a\b)c` → `a\\b\)c`).
- Expected: TG baseline only requires `)`/`\` escaping; space/control
  handling in a bare destination is TG-SILENT (no TG rule found). Whether
  Telegram's destination scanner tolerates a raw space/newline/control or
  terminates the destination there is unverified (the crate's own
  round-trip test at `markdown.rs:351-378` models a permissive decoder,
  it is not Telegram evidence).
- Divergence note: the IR path does not share this exposure for space/
  control/backtick-in-path because `MEK::TextLink.url` is a typed
  `reqwest::Url` (`message_entity.rs:363-365`, consumed at `render.rs:177`):
  probe shows `Url::parse("https://e.com/a b")` → `a%20b`, `\x01` → `%01`,
  backtick → `%60`, `\n` stripped at parse, `\` → `/`. Raw `(` remains
  reachable in both paths; backtick remains reachable in IR opaque-scheme
  queries (R02).
- Status: part of still-open B8-D33. Confidence: **High** (bytes),
  severity low (TG-SILENT).

### R02 — B8-D33 residual: backtick divergence standalone vs IR destination

- Standalone escapes backtick (`link_destination_policy.rs:3`):
  `escape_link_url("https://e.com/a`b")` → `` https://e.com/a\`b ``.
- IR `write_link_destination` (`render/markdown.rs:125-132`) escapes only
  `\` and `)`. Reachable in IR via opaque-scheme query: probe
  `Url::parse("tg://emoji?id=a b`c(d)")` → IR Markdown
  `[t](tg://emoji?id=a%20b`c(d\))` (backtick and `(` verbatim, `)` escaped).
- Expected per TG baseline (`candidates.md:1161`): destination requires
  only `)`/`\` escaping, so the IR set matches the spec and the standalone
  backtick escape is the over-escape. Whether Telegram reads `\`` in a
  destination as an escaped backtick or as backslash+backtick is
  TG-SILENT.
- Status: part of still-open B8-D33 (“two destination policies diverge”).
  Confidence: **High** (divergence), severity low.

**TDLib differential verdict (2026-12-15, pinned rev
`f10611ee1f03f91ddae8185483a1ccfd3d664668`, the same rev as CI
`entity-tdlib-oracle`): TG-TOLERANT — no encoding change warranted.**
Reading the reference implementation directly (Bot API server parses
via TDLib `parseTextEntities`):

- `parse_markdown_v2` TextUrl destination scan
  (`td/telegram/MessageEntity.cpp`): destination runs to the first
  unescaped `)`; `\` + any ASCII (1..126) yields the literal next
  byte. Space, controls, `(` and backtick inside the destination are
  included verbatim — nothing terminates at them.
- `LinkManager::get_checked_link` (`td/telegram/LinkManager.cpp`)
  runs the scanned URL through `parse_url`
  (`tdutils/td/utils/HttpUrl.cpp`), which percent-encodes every byte
  `<= 0x20` in the query part (`%XX`, uppercase hex; trailing
  whitespace trimmed) and keeps all other bytes verbatim, then
  reconstructs via `HttpUrl::get_url()`. Host validation applies to
  the host part only.

Consequences: raw space/control/`(`/backtick in the path/query part
of destinations are accepted by Telegram and normalize to the
percent-encoded (or verbatim) URL — our standalone raw emission and
the IR variant both decode to the same entity URL. Boundary: the
same bytes in the HOST segment (e.g. `https://e x.com/`) fail
`check_url_part` in `parse_url`, `get_checked_link` returns empty
and the entity is silently dropped (label text preserved, no
corruption) — on both emission paths identically, since neither
path can produce a valid link from a spaced host. Trailing
whitespace of the whole destination is trimmed before encoding
(`is_space` run at the query tail), which is likewise symmetric
across both paths. The standalone-vs-IR byte divergence
(R02 backtick escape vs verbatim) is semantically equivalent under
the v2 scanner (`\`` decodes to a literal backtick). No production
change; R01/R02 closed by evidence. (Legacy `parse_markdown` v1 also
slices to the first `)` verbatim per the aiogram port of the same
code, but the renderer targets MarkdownV2, so v2 governs.)

### R03 — B8-D33 residual: `code_block_with_lang` language policy diverges standalone vs IR

- Sites: standalone `markdown.rs:119-121` uses the general text escaper
  `escape(lang)`; IR `render/markdown.rs:134-144` `write_pre_language`
  strips CR/LF and escapes only `` ` `` and `\`. The standalone doc
  (`markdown.rs:114-116`) promises only `` ``` ``/`\` escaping.
- Probe (same input `code` / lang):
  - lang `"ru\nst"`: standalone → ```` ```ru\nst\ncode\n``` ```` (fence
    header splits: language becomes `ru`, `st` becomes first code line);
    IR → ```` ```rust\ncode``` ````.
  - lang `"ru\rst"`: standalone keeps raw `\r` in the header line; IR strips it.
  - lang `"c++"`: standalone → ```` ```c\+\+ ````; IR → ```` ```c++ ````.
    lang `"[python]"`: standalone → ```` ```\[python\] ```` (pinned by the
    existing test at `markdown.rs:287-292`); IR → ```` ```[python] ````.
    lang `"a.b_c"`: standalone `a\.b\_c`; IR `a.b_c`.
  - `` ` `` and `\` agree (both escape).
- Expected: fence-header language is rest-of-line text, not ordinary
  Markdown text; CR/LF must not survive into it, and reserved-char
  backslashes are not part of the TG code/pre escape set
  (`candidates.md:1161`). The IR policy matches that baseline; the
  standalone policy corrupts both the header line (newline) and the
  language name (spurious backslashes, assuming TG does not unescape the
  fence header — TG-SILENT on that point).
- Status: part of still-open B8-D33. Confidence: **High** (divergence),
  severity low-medium (wrong language/split code for exotic langs;
  changing standalone output is a breaking byte change).

### R04 — B8-D34 residual: `tg://` query destinations still pass space/control/backtick/`(`, and `%` is not encoded

- Site: `render/markdown.rs:111-123` `write_tg_query_destination`
  (escapes `\`, `)`, `&`→`%26`, `#`→`%23`), used for CustomEmoji id
  (`:82`) and DateTime format (`:95`).
- Probe confirms the two dossier forgeries stay dead, and shows the
  residual verbatim set: id/format containing space, `\t`, `\n`, `\x01`,
  `` ` ``, `(` pass through, e.g. emoji id `"a b(c)d\ne\x01f`g"` →
  `![t](tg://emoji?id=a b(c\)d\ne\u{1}f`g)`. The pinned B8-D34 test output
  itself contains raw space and `(` (`render/markdown.rs:165`).
- Non-injectivity (new probe): format `"x&unix=999"` and format
  `"x%26unix=999"` produce **byte-identical** output
  `![t](tg://time?unix=123&format=x%26unix=999)`. Under standard
  split-on-`&`-then-percent-decode query parsing both are inert data
  (no forgery); under a decode-then-split parser the literal `%26`
  would revive the duplicate-`unix=` forgery. The reliance on
  split-before-decode is an unmodelled external boundary (already noted
  in `B8D34-fix-review.md` §6; probe adds the byte-identical pair).
- Expected: under TG-SILENT space/control rules this is residual
  B8-D33 surface, not a re-opening of B8-D34. Legitimate values are
  unaffected (`12345`, `wDT`, `dd.MM.yyyy HH:mm` byte-identical, probed).
- Confidence: **High** (bytes), exploitability **Low**.

### R05 — `html::user_mention_or_link` returns the mention unescaped

- Site: `crates/teloxide-renderer/src/html.rs:145-149` —
  `Some(mention) => mention` (verbatim) vs the Markdown twin
  `markdown.rs:209` `escape(&mention)`.
- Probe: `User { username: Some("x</b><script>"), .. }` →
  html `user_mention_or_link` = `"@x</b><script>"`;
  markdown = `"@x</b\\><script\\>"`. The fallback branch escapes correctly
  in both (`html.rs:148` via `link`, `markdown.rs:210` via `escape`).
- Expected: HTML text-context escaping (`&<>`, the crate's `escape()`),
  matching the Markdown twin. `User::mention()` is `format!("@{username}")`
  with no validation (`teloxide-core/src/types/user.rs:55-57`) and
  `username` is a plain `String` field (`user.rs:25`); core itself treats
  wire-supplied usernames as untrusted in `tme_url()` (`user.rs:69-71`).
- Severity: low-medium — requires a hostile/forged `User` value (genuine
  Telegram usernames are charset-restricted server-side), but the value
  is attacker-shaped data in the threat model the codebase already
  assumes. Previously noted as an observation in `B8D28-fix-review.md`
  §2, not filed as a defect. Confidence: **High**.

### R06 — B8-D29 status record only (deferred by triage, no fix proposed)

- Site: `markdown.rs:91` `output.push_str(text)` in `link()`;
  `user_mention()` (`markdown.rs:101-103`) shares the path.
- Probe (unchanged from the dossier): label `x](https://evil.example/) [y`
  with url `https://e.com/` → `[x](https://evil.example/) [y](https://e.com/)`;
  `user_mention(UserId(7), "a](https://evil/)")` →
  `[a](https://evil/)](tg://user?id=7)`.
- Contrasts (checked): `html::link` escapes its label (`html.rs:77`);
  `markdown::user_mention_or_link` escapes before calling `link`
  (`markdown.rs:210`); the IR path escapes label text via the text writer
  (`render.rs:340-344`). Other standalone Markdown builders
  (`bold`, `italic`, …) document raw-markup inputs; `link()`'s doc
  (`markdown.rs:79-81`) promises only URL escaping and does not mark the
  label as raw markup.
- Status: **open, deferred by triage decision (split API)** per
  `docs/audit/triage-2026-12-14.md:24`. Recorded here without a fix
  proposal, as instructed.

### R07 — checked-clean + one TG-SILENT residual (HTML attributes)

- All string-valued HTML IR attributes route through `write_attribute`
  (`render/html.rs:103-113`): Pre lang (`:46`), TextLink url (`:57`),
  CustomEmoji id (`:75`), DateTime format (`:89`). Standalone
  `html::link` href (`html.rs:76`) and `code_block_with_lang` lang
  (`html.rs:103`) share the same helper (B8-D28 fix holds).
- The only IR attribute interpolations **not** through `write_attribute`
  are numeric and safe by type: TextMention id `u64`
  (`render/html.rs:66`, kind at `render/tag.rs:83`; Markdown twin
  `render/markdown.rs:73`) and DateTime `unix_time: i64`
  (`render/html.rs:85`, `render/markdown.rs:92`; digits/sign only,
  extremes pinned at `render.rs:794-817`). `user_mention` in both
  standalone modules interpolates a `UserId(u64)` into the URL then
  escapes/escapes-destination via the shared path — digits only.
- Residual (shared by standalone and IR, no divergence): `write_attribute`
  passes space, LF, CR, tab and C0 controls verbatim inside the quoted
  attribute. Quote-breakout is impossible (B8-D28 closed), but token
  semantics are not preserved: probe `class="language-a b"` and
  `class="language-ru\nst"` (both paths identical) split the class token;
  `html::link("https://e.com/a\nb","t")` emits a raw newline in `href`.
  TG-SILENT; acceptance/UX risk only. Confidence: **High** bytes, severity low.

## Surface 2 — serde plain-`Value` dispatch / duplicate keys

Grepping `crates/teloxide-core/src/types/*.rs` for `Value::deserialize`:
**no plain-Value dispatch remains**. Every hit is
`UniqueJsonValue::deserialize` / `UniqueBinaryJsonValue::deserialize`
(`message.rs:296,1385`, `update.rs:827`, `rich_message.rs:20,22`,
`wire_decode.rs:193`). Manual `Map` builds were audited impl by impl.

### S01 — `MessageApiKwargs` direct deserialization collapses duplicates last-wins

- Site: `message.rs:949-950` — `let value = map.next_value::<Value>()?;`
  then `fields.insert(key, value)` with no duplicate check (the only
  unchecked `fields.insert` left in a manual `Deserialize` impl).
- Probe (direct entry point): `serde_json::from_str::<MessageApiKwargs>`
  - `{"x_ext":1,"x_ext":2}` → **OK**, `get("x_ext") = 2` (first lost);
  - `{"x_ext":{"a":1,"a":2}}` → **OK**, nested collapses to `{"a":2}`;
  - `{"x_ext":1,"\u0078_ext":2}` → **OK**, decoded-duplicate collapses to `2`;
  - `{"x_ext":{"a":1,"\u0061":2}}` → **OK**, `{"a":2}`.
- Mitigations probe-verified: through `Message` (MessageKind boundary,
  `message.rs:296`) the same payloads are `ERR duplicate decoded JSON
  object key`; through `MessageCommon` directly they are also `ERR`
  (the sibling flattened `MediaKind`, `message.rs:1114-1115`, runs the
  whole buffered map through `UniqueJsonValue` at `:1385` first).
  Exposure is therefore the standalone public `MessageApiKwargs`
  deserialization only — a pub type with a pub `Deserialize` impl whose
  stated purpose is retention (“Values are retained as JSON values”,
  `message.rs:840`) and whose visitor comment asserts the opposite
  (`message.rs:945-946`: “The MessageKind boundary checks decoded
  duplicates before this flattened map is deserialized” — true for the
  flattened use at `message.rs:1144-1145`, false standalone).
- Expected: duplicate decoded keys (top-level retained keys and nested
  inside retained `Value`s) rejected, consistent with every
  `UniqueJsonValue` path. Confidence: **High** (bytes), severity
  low-medium (niche entry point; primary paths already reject).
  Programmatic `try_insert` (`message.rs:888`) intentionally overwrites
  and returns the old value — not a deserialize path, clean.

### S02 — `InputPollOption`: flattened `Option` silently drops duplicated / malformed formatting

- Site: `input_poll_option.rs:30-39` (derive helper),
  `#[serde(flatten)] formatting: Option<InputPollOptionFormatting>`
  at `:35` (enum at `:66-76`).
- Probe:
  - duplicate `"text"` → `ERR duplicate field` (derive, clean);
  - duplicate `"text_entities"` with distinct values (bold, then italic)
    → **OK, first wins** (Bold kept, Italic silently dropped);
  - both `"text_parse_mode"` and `"text_entities"` present → whichever
    key appears first on the wire wins, the other is silently dropped;
  - duplicate field *inside* an entity (`"offset":0,"offset":1`, or
    duplicate `"type"`) → **OK with `formatting = None`** — the whole
    flattened payload is silently discarded instead of erroring;
  - duplicate unknown key → OK ignored (serde default).
- Mechanism: serde’s flattened-`Option` enum trial takes the first
  matching variant key in the buffer and degrades trial failure to `None`.
  The codebase already knows this anti-pattern: `KeyboardButton`’s
  manual visitor exists precisely because “a flattened Option would
  discard malformed requests” (`keyboard_button.rs:48-50`).
- Expected: duplicate formatting keys rejected (and malformed
  `text_entities` not silently converted to `None`), consistent with the
  duplicate-field rejection the same struct applies to `"text"`.
  Severity low (send-side input type; `Deserialize` is a round-trip
  convenience — but silent formatting loss on malformed input is real).
  Confidence: **High** (probe), severity as stated.

### S03 — B1-D08 record (per instructions: recorded, not re-proposed)

`UniqueJsonValue` without binary dispatch remains at:

- `message.rs:296` (`MessageKind`), `message.rs:1385` (`MediaKind`),
  `update.rs:71` (`Update` visitor nested values), `update.rs:827`
  (`UpdateKind`); inherited by `MaybeInaccessibleMessage`
  (`maybe_inaccessible_message.rs:48` delegates to `Message`).
- Root cause unchanged: `UniqueJsonValue::deserialize` hardcodes
  `human_readable: true` (`unique_json_value.rs:117`), so on
  non-human-readable formats these paths still interpret input as JSON
  `Value` semantics, including singleton-map Number reconstruction via
  serde_json’s private marker (`unique_json_value.rs:227-234`).
- Correct dispatch pattern exists elsewhere and was **not** applied here:
  `rich_message.rs:19-23`, `input_message_content.rs:92-108`,
  `wire_decode.rs:190-195` (all dispatch on `is_human_readable()`).
- Status: already filed as B1-D08 (open). No runtime binary probe run;
  code-verified only. Confidence: **High** (code).

### Checked-clean (no candidate)

- `RichText` / `RichTextObject` / `RichBlock` (`rich_message.rs:114,229,560`
  via `unique_value` dispatch at `:15-24`): probe — duplicate `"type"`,
  duplicate nested `"text"` → `ERR duplicate decoded JSON object key`.
- `InputMessageContent` (`input_message_content.rs:80-109`): duplicate
  non-rich keys rejected at `:89-91` with `Unique*` values at `:92-96`;
  duplicate `rich_message` at `:100-102`; human-readable rich payload is
  captured raw (`:104`) but nested duplicates are rejected downstream by
  `validate_unique_json_keys` (`input_rich_message.rs:229`). Probe —
  nested dup in bold text, dup `"blocks"` key, and type-not-first block
  with nested dup all `ERR`.
- `Update` visitor (`update.rs:60-72`): duplicate `update_id` and
  duplicate other keys rejected, nested values `UniqueJsonValue` —
  probe `ERR` (top-level and nested inside `message`). Direct
  `UpdateKind` (`update.rs:827`) and direct `MediaKind` probe `ERR`.
- Slot-checked manual visitors: `File` (`file.rs:62-74` `read_once`),
  `KeyboardButton` known/request fields (`keyboard_button.rs:71-101`),
  `KeyboardButtonPollType` `"type"` (`keyboard_button_poll_type.rs:61-63`,
  pinned by existing test). Probe: duplicate known fields `ERR` in all.
- `ButtonRequest` via derive `RawRequest` (`keyboard_button.rs:281`):
  probe duplicate `request_contact` and nested duplicate `request_id`
  in `request_chat` → `ERR duplicate field`.
- `wire_decode`: `buffer_until_tag` top-level uniqueness via seen-set
  (`wire_decode.rs:259-265`); its `object.insert` (`:278`) runs only
  after uniqueness, and binary field values are `UniqueBinaryJsonValue`
  (`:193-194`). The human-readable `RawValue` capture is mitigated at
  the sole entry point by `validate_unique_json_keys`
  (`input_rich_message.rs:229`); type-first path uses `UniqueKeyMap`
  (`wire_decode.rs:94-129`, wired at `local_macros.rs:2346-2348`).
- `metadata_fields.insert` (`message.rs:458`): source is an already
  unique `Value::Object` (post-`UniqueJsonValue`), each common field
  removed once — duplicates impossible.
- `StoredUpdate` (`update.rs:464-476,506-546`): derive helper with
  `deny_unknown_fields` (duplicate known field → derive error); nested
  `update` raw text re-decoded through the duplicate-checked `Update`
  path (`:526`). `QuarantinedUpdate::new` (`update.rs:365-368`):
  duplicate `update_id` → `ERR` (probe); other nested duplicates are
  retained byte-exact in the raw payload (probe: raw unchanged) —
  documented “validates only the identifier” (`update.rs:360-364`),
  quarantine preserves bytes, so no silent collapse. Clean by design.
- Duplicate *unknown* keys in derived/manual structs whose types retain
  nothing unknown (`KeyboardButton`, `File`, `KeyboardButtonPollType`,
  `ButtonRequest` probes → OK ignored): standard serde behaviour for
  dropped fields, no retained data is lost. Distinguished from S01/S02,
  where retention/flattened payload is the point of the type.
- Scalar manual impls (`BotSubscriptionState`, `Percentage`, `Rgb`/`Argb`,
  `LivePeriod`, `UntilDate`, `Mime`, `True`/`False`, file references):
  no map to collapse. Serialize-side `map.insert("type", …)`
  (`rich_message.rs:325`): inserts into a freshly serialized object
  whose payload structs have no `"type"` field — not a deserialize path.

## Summary table

| ID | Site | Fact | Severity | Confidence |
|---|---|---|---|---|
| R01 | `markdown/link_destination_policy.rs:2-4` | space/control/`(` raw in standalone destination | low (B8-D33 open) | High bytes / TG-SILENT |
| R02 | standalone vs `render/markdown.rs:125-132` | backtick escaped standalone, verbatim IR | low (B8-D33 open) | High |
| R03 | `markdown.rs:120` vs `render/markdown.rs:134-144` | lang newline splits fence standalone; reserved-char over-escape | low-medium (B8-D33 open) | High |
| R04 | `render/markdown.rs:111-123` | tg:// dest: space/control/backtick/`(` verbatim; `%26` non-injective | low (B8-D34 residual) | High bytes / Low exploit |
| R05 | `html.rs:147` | `user_mention_or_link` mention unescaped (HTML) vs escaped (MD) | low-medium | High |
| R06 | `markdown.rs:91` | B8-D29 label breakout — **deferred by triage, status only** | medium (known) | High |
| R07 | `render/html.rs:46,57,75,89` | all string attrs via `write_attribute`; numeric attrs safe-by-type; whitespace TG-SILENT residual | low | High |
| S01 | `message.rs:949-950` | direct `MessageApiKwargs` dup keys/nested last-wins | low-medium | High |
| S02 | `input_poll_option.rs:35` | flattened `Option`: dup formatting first-wins; malformed entities → `None` | low | High |
| S03 | `message.rs:296,1385`; `update.rs:71,827` | `UniqueJsonValue` without binary dispatch (B1-D08 record) | medium (known) | High (code) |

No tree code was modified by this hunt (probe crate lived outside the
worktree and was deleted; the only new tree file is this report). Note:
`crates/teloxide/src/dispatching/dispatcher.rs` acquired a test-only
diff from a parallel session in the shared tree during the hunt — not
touched by this hunt; pre-existing untracked `scripts/audit_inventory.py`
also untouched.
