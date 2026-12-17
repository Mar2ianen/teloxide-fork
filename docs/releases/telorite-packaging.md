# Telorite package transition

The fork uses the Cargo package names below to avoid collisions with upstream.
This is a naming transition, not a version bump or a publication notice.

| Package | Rust library name |
| --- | --- |
| telorite | telorite |
| telorite-core | teloxide_core |
| telorite-macros | teloxide_macros |
| telorite-auth | teloxide_auth |
| telorite-moderation | teloxide_moderation |
| telorite-renderer | teloxide_renderer |
| telorite-statistics | teloxide_statistics |
| telorite-storage | teloxide_storage |
| telorite-url | teloxide_url |
| telorite-dptree | dptree |

Supporting packages keep their Rust identifiers to avoid unrelated source and
generated-code changes. The facade uses telorite as its canonical Rust crate
name. Cargo consumers who want to retain teloxide imports can use the dependency
alias teloxide with package = "telorite". The BotCommands derive resolves the
actual direct dependency, including arbitrary Cargo aliases.

## Archive rehearsal and publication prerequisites

- Workspace path aliases normalize to versioned registry dependencies in the
  Cargo archives. The facade uses telorite-dptree 0.6.0 directly from crates.io;
  the dptree import name is unchanged. See [Telorite/dptree #15](https://github.com/Telorite/dptree/pull/15).
- An offline rehearsal can supply later packages with earlier local archives
  in a temporary Cargo vendor source. This verifies archive resolution without
  uploading anything. Run the normal package and CI checks as well.
- Before a separately authorized publication, confirm ownership/name
  availability and publish in dependency order: telorite-dptree and
  telorite-url first; then telorite-core and telorite-macros; then
  telorite-storage and telorite-renderer; then telorite-auth,
  telorite-moderation, and telorite-statistics as needed; and telorite after
  its dependencies are available. An archive rehearsal does not reserve names,
  grant ownership, or publish a release.
- telorite-statistics remains experimental for the 0.21 line.
