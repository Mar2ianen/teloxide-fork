# Update listeners, REPL, sugar, utils, drafter

Evidence: батч [B6](../batches/B6-teloxide-listeners-utils.md) на `00e24f93`
(read-only аудит; его тесты батчем NOT RUN).

## Архитектура

- `UpdateListener` (`update_listeners.rs:59-94`): `stop_token()` +
  `hint_allowed_updates()` поверх supertrait `AsUpdateStream`. Реализации:
  `Polling<B>` (long polling через `Requester::get_updates`) и axum webhook
  listener (`StatefulListener` поверх ограниченного `mpsc::ReceiverStream`,
  default 256).
- Watermark подтверждения polling продвигается только когда update *выдан*
  потребителю, а не при буферизации; initial drop потребляется до dispatch и
  re-arm только при явном API-reject; `allowed_updates` повторяется до первого
  успеха; stop — по поколениям; shutdown выполняет
  `get_updates(limit=1, timeout=0)` acknowledgement.
- Подтверждение webhook = enqueue в ограниченную очередь (401/400/422/503 по
  случаям); quarantine применяется при ровно одном валидном `update_id`.
- REPL — тонкие обёртки над `Dispatcher` с ctrlc-обработкой. Sugar добавляет
  blanket extension traits; единственный stateful кусок — пагинация
  Star-транзакций.
- Drafter: `DraftSink` → общий source (latest-wins `ReplacePreview` или
  accumulator) → единственный Tokio worker (mpsc capacity 16) → Telegram
  backend → limiter (in-process или core-outbound). Terminal ops — сериализованные
  команды на том же worker.

```mermaid
sequenceDiagram
    participant TG as Telegram
    participant P as PollingStream / axum webhook
    participant D as Dispatcher
    participant H as Handler (+ optional Drafter worker)
    TG->>P: Update stream
    P->>D: Result&lt;Update, Err&gt; items
    D->>H: dispatch (errors to error handler, loop continues)
    H-->>D: done / error
    D->>P: stop token on shutdown, drain to None
```

## Контракты, которые стоит цитировать

- Проверка секрета webhook: `secret_header != secret` → 401 — но если
  сконфигурированный секрет `None`, сравнение проходит для любого запроса
  (B6-D01, medium; верифицировано в `axum.rs:325-328`). Сравнение не
  constant-time (B6-D02, FIXME в исходниках).
- `hint_allowed_updates` расходится: polling молча перезаписывает, webhooks
  полностью игнорируют (B6-D07).
- Отмена dispatch-future оставляет `ShutdownToken` не в `Idle`; повторный
  dispatch после этого паникует (B6-D08, `utils/shutdown_token.rs:138-163`).

## Дефекты

B6-D01…D13 — см. [реестр дефектов](../defects.ru.md). `unsafe` в области нет
(crate-level `#![forbid(unsafe_code)]`).
