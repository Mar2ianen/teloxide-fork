# Teloxide method generator

This standalone test workspace compares the candidate generator with the
checked-in payload files, setters, payload module declarations, Requester,
forwarding macro and types-check tests. It checks bytes and the complete payload
filename set; it never writes to the Teloxide tree.

Run from the root of the Teloxide checkout:

```sh
RUSTFMT="$(rustup which rustfmt)" \
  cargo test --locked --manifest-path tools/tba-backend-parity/Cargo.toml
```

Set `TELOXIDE_PARITY_ROOT` to an absolute path to check another Teloxide
checkout. Keep the same formatter as that checkout. This does not validate all
generated type modules or replace the current generator.

The separate Cargo workspace keeps the backend's
`serde_json/arbitrary_precision` out of the regular Teloxide test graph.

Run the generator with `cargo run --locked --manifest-path tools/tba-backend-parity/Cargo.toml -- --check` or `--stage NEW_DIRECTORY`. See [the generator runbook](../../docs/development/bot-api.md).
