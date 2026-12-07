# Dialogue state and storage

Inherit root, framework and dispatching instructions.

- Own dialogue lifecycle, typed state/storage abstraction and existing backend/serializer adapters. Application business state and schema belong to applications; Bot API types belong to core.
- Preserve key identity, state transitions, serialization and persistence formats, backend error semantics and documented atomicity. No destructive migration, schema change, new cache or storage backend without explicit approval.
- Do not report a successful state update before the backend confirms it. Preserve cancellation and concurrency contracts; distinguish missing state, invalid data and backend outage. Do not silently discard or overwrite unreadable state.
- Test cross-version persisted fixtures where supported, roundtrips, missing/invalid data, concurrent operations, failures and relevant feature combinations. Use real SQLite/PostgreSQL/Redis integration for backend-specific behavior; mocks are not proof of transaction semantics.
- Prove changed pure dialogue state or key/transition policy in Lean and document assumptions about storage, transaction isolation and external serializers. Test those boundaries separately.

- Evaluate consistency between the dispatcher's ordering key and the actual storage key when either changes; demonstrate whether concurrent handlers can lose updates. Test two competing writes and interrupted transitions where the existing storage contract promises protection. Do not claim exactly-once or transactional effects from an in-memory mock.
