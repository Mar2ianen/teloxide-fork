# Stability and compatibility

[Русский](STABILITY.ru.md) · [Contributing](CONTRIBUTING.md)

Teloxide is a development fork that aims to preserve documented Rust APIs and observable behavior while tracking Telegram Bot API. This policy distinguishes public compatibility from private implementation details. It does not promise that Telegram itself is backward compatible or that every historical bug is preserved.

- Each published crate has its own version, release channel and immutable release tag. The latest applicable actually released version is the primary compatibility reference for that crate. Release candidates can be compared with the applicable published RC; changes to a prerelease contract still require review and documentation. A moving branch or a manifest version is not a release.
- Follow the repository's independent crate versioning policy. Before 1.0, compatible fixes normally use patch releases; public additions or breaking changes use the minor version according to the release policy. At or after 1.0, follow the established SemVer policy. A 1.0 milestone is an explicit maintainer decision.
- Changes in public Rust types, traits, features, method signatures, macro grammar, documented errors, wire encoding and promised persistence/runtime semantics are reviewed against released behavior. Additive features must not silently change existing behavior through Cargo feature unification, except for explicitly documented, reviewed contracts.
- When Telegram changes its API, follow the exact target version's official specification. Preserve source compatibility or provide a migration path when feasible. Document any necessary break, why a compatible alternative is insufficient, and package/version impact. Security or correctness fixes may legitimately change historical behavior; they still require explicit review and release notes where applicable.
- Prefer deprecation and compatibility aliases before removal where appropriate. There is no new fixed deprecation interval in this proposal: the maintainer must approve the scope and removal release. Do not silently remove public functionality.
- Historical comparisons are regression evidence, not proof that the old result was correct. Material differences require classification, reproducible evidence, and a reviewed decision. Unexplained or unauthorized contract changes block readiness.
- Private implementation details, unspecified diagnostic text, and noncontractual representation/order may change, but this is not permission to change promised output or hide useful errors. Preserve documented guarantees; state known limits explicitly.

See the [release policy](docs/development/release.md), [compatibility runbook](docs/development/compatibility.md), and [verification policy](docs/development/verification.md). The engineering proposal does not claim that every future compatibility check has already been implemented.

## Platform support

Native Rust is the primary supported environment of this fork. Existing WASM
compatibility is preserved where practical; changes must not deliberately break
it without a substantive, reviewed reason.

Active WASM support requires both:

- Actual downstream consumers with a concrete WASM use case.
- A maintainer responsible for WASM compatibility, dedicated tests and CI,
  regression triage, and maintenance of the supported target and feature matrix.

Until both conditions are met, WASM compatibility is best-effort, not a release
guarantee. This policy does not assert that any current crate or feature
combination builds or works on WASM. Contributions improving compatibility
without compromising native correctness are welcome. Native validation and
existing formal verification requirements remain unchanged.
