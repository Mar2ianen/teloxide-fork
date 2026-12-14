# Dispatching — Dispatcher, хендлеры, жизненный цикл dialogue

Evidence: батч [B5](../batches/B5-teloxide-dispatching.md) на `00e24f93`
(батч прогнал lib-тесты dispatching — 42 passed/1 ignored, 49 с `macros`,
33 dispatcher-теста с `update-queue-limit`, 7 с `tracing`, и интеграционные
dialogue/dialogue_atomic — все PASS). Независимое ревью запущено против
перебазированной базы `60ef6e74`.

## Архитектура

```mermaid
sequenceDiagram
    participant L as UpdateListener
    participant D as Dispatcher loop
    participant W as Per-key worker
    participant H as Handler (dptree)
    participant S as Dialogue storage
    L->>D: Update stream
    D->>W: enqueue by distribution key (per-key FIFO)
    W->>H: invoke with DependencyMap injection
    H->>S: load/save dialogue (enter/get_or_default)
    H-->>W: Ok / Err / panic
    W-->>D: completion -> error policy if Err
    Note over D: shutdown: stop token -> drain -> Idle
```

State machine жизненного цикла (`ShutdownToken`): `Idle → Running →
ShuttingDown → Idle`. Контракты, зафиксированные B5: per-key FIFO по
distribution key, at-most-once на admission без dedupe, backpressure через
ограниченные очереди воркеров, panic containment в хендлерах, graceful
shutdown через stop token + drain.

## Ключевые риски (подтверждены батчем по коду; spot-check'и координатора)

- **B5-D01 (high)**: суммарная конкурентность безлимитна по умолчанию
  (`for_each_concurrent(None)` в `dispatcher.rs:1176` на `60ef6e74`);
  глобальный предел — opt-in фича `update-queue-limit`, не входящая в `full`.
- **B5-D04 / B6-D08**: отмена dispatch-future «кирпичит» Dispatcher (токен не
  возвращается в Idle; повторный dispatch паникует) и утекает detached workers.
- **B5-D03**: нет таймаута хендлера и нет границы grace shutdown — один
  зависший хендлер вешает ключ, затем цикл, затем shutdown.
- **B5-D07**: гарантии порядка молча требуют совпадения кастомного
  distribution key с dialogue key.

## Features

`update-queue-limit` (opt-in глобальный предел), `macros` (интеграция
BotCommands), `ctrlc_handler`, `tracing`, storage-фичи проксируются в
teloxide-storage. B5-D16: cloudflare/turso storage-фичи существуют без
re-export в teloxide.

## Дефекты

B5-D01…D18 — см. [досье кандидатов](../candidates.md) (класс, repro, контракт,
предложения исправлений и влияние по каждому кандидату).
