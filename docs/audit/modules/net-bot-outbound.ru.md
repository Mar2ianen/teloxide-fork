# Транспорт (`net`), клиент `Bot` и outbound-шедулер

Evidence: батч [B3](../batches/B3-core-net-bot-outbound.md) на `00e24f93`
(прочитано 19 774 строки; тесты инвентаризированы grep'ом, батчем NOT RUN).
`unsafe` в области нет (crate `#![forbid(unsafe_code)]`).

## Архитектура

Четыре слоя (детали и диаграммы — в B3):

1. **Транспорт**: клонируемый handle `Bot` (`Arc<str>` токен, `Arc<Url>`,
   `reqwest::Client`); сгенерированная реализация `Requester` в `bot/api.rs`
   строит `JsonRequest`/`MultipartRequest`; ответы читаются целиком в `String`
   и парсятся как untagged `TelegramResponse<T>` внутри `stacker::maybe_grow`
   (red zone 2 MiB / рост 8 MiB); `Vec<Update>` парсится поапдейтно для
   quarantine. Рентрантов в транспорте нет: любой 5xx спит фиксированные 10 c,
   затем тело читается в любом случае.
2. **Pure scheduler** (`outbound/scheduler.rs`): детерминированная,
   параметризованная временем state machine поверх jobs со scope/class/
   priority/weight; admission проверяет window reservations, penalties и
   rolling windows; заблокированный кандидат резервирует первое блокирующее
   окно, поздние потребители окна паркуются за ним FIFO; aging поднимает
   effective priority (+1 за квант, с капом).
3. **Actor**: Tokio-задача, владеющая состоянием шедулера; ограниченный acquire
   channel (fail-fast `QueueFull`) плюс unbounded lifecycle channel, чтобы
   синхронные `Drop`-завершения никогда не блокировались; cancellation
   линеаризуется общим `Arc<AtomicU8>` токеном.
4. **Adaptor + outbox**: `Outbound<R>` оборачивает любой `Requester`, получает
   permit, вызывает `permit.start()` перед построением внутреннего запроса,
   завершает ровно один раз; никогда не ретраит. Durable outbox: lease-fenced
   `OutboxStore`, задокументирована at-least-once доставка, claims exactly-once
   нигде нет.

```mermaid
stateDiagram-v2
    [*] --> ReadyCandidate: enqueue immediate
    ReadyCandidate --> GrantedInFlight: grant_ready (budget debited)
    ReadyCandidate --> Blocked: window/penalty blocks
    ReadyCandidate --> ReservedParked: active reservation on window
    Blocked --> ReadyCandidate: promote / refund re-arm
    ReservedParked --> ReadyCandidate: promote_reservations (one head per tick)
    GrantedInFlight --> Completed: Success / Failed / RetryAfter
    GrantedInFlight --> BudgetRefunded: NoRequest completion only
```

## Ключевые контракты

- Один enqueue ⇒ не более одного permit; FIFO внутри effective priority и
  строго FIFO внутри ordering lane. Rolling budget списывается при grant и
  возвращается только по явному `NoRequest`; drop permit'а сообщает
  `CancelledAfterGrant`, без refund.
- Шедулер никогда не ретраит; retry-политика — у вызывающего. Дедлайн
  `RetryAfter` заякорен в `penalty_observed_at + duration`, чтобы поздняя
  обработка не продлевала заморозку.
- `is_api_error()` истина только для определённых ответов сервера
  (`Api`/`RetryAfter`/`MigrateToChatId`) — задокументированная защита от replay
  неоднозначных сетевых ошибок. B3-D07: `OutboundRequestError` это теряет.

## Дефекты

B3-D01…D17 (1 high, 6 medium, 10 low) — см. [реестр дефектов](../defects.ru.md).
Главное: **B3-D01** — припаркованные задачи могут бессрочно зависать, пока актор
спит ~365 дней (механизм spot-verified координатором в `scheduler.rs:1362-1366`,
`BLOCKED_FOREVER_DELAY` в `scheduler.rs:41`); **B3-D02** — succession резерваций
нарушает FIFO, причём неверный порядок (`[0,1,3,2]`) сейчас запинен тестом.
