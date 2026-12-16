# Turso 0.8.4 checkpointed fixture

`turso-0.8.4.db` is the synthetic WAL-mode fixture from [PR #636](https://github.com/Mar2ianen/teloxide-fork/pull/636), commit
`1054a4e4c74c047747db59808b2adb42ef5eb8bc`, copied byte-for-byte.

- Size: 20,480 bytes.
- Git blob: `1ee70d994070a8679437424e4a82f454fee5dc69`.
- SHA-256: `6f4e9ba3391d7fca57073252eb30803f605b52024f027bd81a36dd71369fbd97`.

The database contains only the two Storage V2 tables and their primary-key
indexes. In `teloxide_storage_v2` the scope `fixture-scope` contains
`alpha = b"hello-084"` and `beta = b"second-value-084"`, both at version 1;
`teloxide_storage_v2_leases` is empty. No sidecars or application data are
included.

To recreate the logical contents, open a fresh file with
`TursoKvStorage::open` built against `turso = "=0.8.4"`, put the two byte
values once into the indicated scope, checkpoint the WAL, and close all
handles before copying the database file. This is a logical recipe, not a
claim that a regenerated file has the same binary hash.

The test opens a scratch copy with the currently pinned engine, reads both
values, closes the handle, and repeats after reopening the file. It is not
evidence of compatibility with an untested Turso release or of crash
recovery from an uncheckpointed WAL.
