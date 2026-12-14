# Payloads, запросы и адапторы (teloxide-core)

Evidence: батч [B2](../batches/B2-core-payloads-requests.md) (батч PASS:
фильтрованные lib-тесты 49 passed; codegen-drift тесты 4 passed;
интеграционные `adaptor_forwarding_equivalence`/`cache_me_invalidation`/
`cache_me_concurrent`/`keyboard_style_validation`/`timeout_hint_contract` —
34 passed).

## Архитектура

```mermaid
flowchart LR
    P[Payload structs<br/>205 methods] --> R[Request trait<br/>JsonRequest / MultipartRequest]
    R --> B[Bot Requester impl<br/>bot/api.rs generated]
    B --> A[Adaptors: CacheMe / Throttle / Trace / Erased / DefaultParseMode]
    A --> N[net transport]
    V[Validate trait<br/>24/205 payloads hooked] -.-> R
```

- Payload выводятся кодогенерацией (`payloads/**`), каждый реализует `Payload`
  с `ResponseType`; assoc-типы `Bot::method()` выбирают JSON vs multipart.
  Адапторы оборачивают любой `Requester` и форвардят всю поверхность методов.
- Валидация (`requests/validation.rs`) — на хуках: сегодня schema-хуки несут
  только ephemeral/rich/draft/inline семейства (B2-D04).

## Ключевые контракты и пробелы

- **B2-D01 (high)**: два payload объявляли `MultipartPayload`, но `Bot`
  маппил их в JSON — висячий `attach://`. На `60ef6e74` ReplaceStickerInSet
  исправлен; EditEphemeralMessageMedia остаётся JSON (проверено координатором).
- Контракт `send_ref` без копирования нарушен клонированием в
  `DefaultParseMode` (B2-D02, перепроверено — присутствует).
- `ErasedRequester` трижды перечисляет 205 методов и никогда не Send/Sync
  (B2-D06).

## Дефекты

B2-D01…D14 — см. [досье кандидатов](../candidates.md). Ревью запущено.
