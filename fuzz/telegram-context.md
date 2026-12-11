# Telegram-specific semantic fuzzing

`telegram_context` turns input bytes into small, valid-shaped synthetic Bot API
fixtures. It reuses the public codecs and getters. The different cases check:

- Plain reply quotes: exact text, optional manual flag, exact quoted entity
  type and UTF-16 span, and source position distinct from the in-quote
  offsets. The outgoing `ReplyParameters` must encode that exact position
  and preserve omission when entities weren't supplied.
- Rich reply quotes: ordered, typed fragments with nested formatting;
  outgoing quote fragments and a UTF-16 position in the LF-joined text.
- Forwarded photos: all four `MessageOrigin` variants; the original sender,
  chat, post ID, signature and date remain separate from the receiving
  message. Caption entities preserve their Unicode span. A synthetic
  external reply has its own origin and typed media.

Run with a disposable copy of the binary fixture seeds:

```sh
cd fuzz
corpus=$(mktemp -d)
cp -a seeds/telegram_context/. "$corpus/"
cargo +nightly fuzz run telegram_context "$corpus" -- -seed=20261210 -runs=50000 -max_len=512
```

The generated values are synthetic. These are local wire and public API
invariants, not tests of Telegram server acceptance or proof of coverage
outside the generated domain. Record a minimized sanitized failure seed
before changing expectations.

`renderer_blockquote` is separate and enables only the test workspace's
`renderer` feature. It compares exact HTML and MarkdownV2 on valid
line-aligned Unicode ranges for both ordinary and expandable blockquotes.
The expected markup is constructed independently of the renderer's tag
ordering and offset traversal.

```sh
cd fuzz
corpus=$(mktemp -d)
cp -a seeds/renderer_blockquote/. "$corpus/"
cargo +nightly fuzz run renderer_blockquote "$corpus" --features renderer -- -seed=20261210 -runs=100000 -max_len=512
```
