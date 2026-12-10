# Legacy mirror snapshot

`custom_v2.json` here is a byte copy of the former
`crates/teloxide-core/custom_v2.json` at teloxide PR #510 commit
`16e8baee` (SHA-256
`9d8eaa8b014737f46b86fe8b3c56d451627a100e9153d8ab4df001a2c35c99eb`),
kept solely as the historical comparison input for the pinned
drift sets (`legacy-object-field-debt.json`, `method-mirror-drift.json`)
in the DOM lane and the Python audit. No production or check code
reads it as a schema source anymore: `get_api_schema()` and
`ron_check` read the DOM IR, and `schema.ron` is generated.
