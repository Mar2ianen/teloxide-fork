# Кандидаты в дефекты — ожидают одобрения мейнтейнера

**Гейт одобрения (14.12.2026):** ничто из этого списка не исправляется, не
рефакторится и не оптимизируется, пока мейнтейнер явно не одобрит конкретного
кандидата. Коммиты документации аудита одобрения исправлений не означают.

TG-вердикты сверены с официальной документацией Telegram Bot API
(запрошено 14.12.2026): `getUpdates`, `setWebhook`, `ResponseParameters`,
`MessageEntity`, конверт ошибок в «Making requests».

Ключ вердиктов: **CONTRADICTS-TG** = противоречит официальному контракту TG ·
**CONSISTENT** = соответствует контракту TG (кандидат — эргономика/политика
teloxide) · **TG-SILENT** = TG-дока молчит; выбор политики teloxide ·
**N-A** = не вопрос TG-контракта (внутреннее/CI/процесс).

## Главный вывод

Из 44 доступных кандидатов (B3+B6+B9+DOC) **ни один не противоречит
официальному контракту Telegram**. Все — внутренняя корректность teloxide,
robustness, security-эргономика или CI. Подтверждённые факты TG: updates
хранятся ≤24 ч; `getUpdates` offset обязан быть *высший полученный id + 1* и
пересчитываться после каждого ответа (watermark polling согласован);
`secret_token` опционален на стороне сервера (header шлётся только «if
specified»); entity offset/length — в UTF-16 code units (инвариант G8
согласован); `retry_after` — секунды до возможного повтора запроса (scope не
обещан); содержимое `error_code` прямо названо «subject to change».

## B3 — транспорт / outbound (17)

| ID | Sev | TG-вердикт | Кандидат | Решение |
|---|---|---|---|---|
| B3-D01 | high | TG-SILENT | Припаркованные задачи зависают бессрочно (promote одна голова за тик; актор спит ~365 дней) | ожидает |
| B3-D02 | medium | TG-SILENT | FIFO нарушен при succession резерваций (тест пинит `[0,1,3,2]`) | ожидает |
| B3-D03 | medium | N-A | Паники актора молча глотаются; переполнение `Instant` на экстремальных длительностях | ожидает |
| B3-D04 | medium | TG-SILENT | HTTP-ответы материализуются в память без лимита | ожидает |
| B3-D05 | medium | TG-SILENT | Любой 5xx спит 10 c; статус/`error_code` отбрасываются (TG: error_code «subject to change») | ожидает |
| B3-D06 | medium | TG-SILENT | Общий таймаут 17 c управляет long-poll/upload; `timeout_hint` отброшен | ожидает |
| B3-D07 | medium | N-A | `OutboundRequestError` теряет source chain и классификацию `is_api_error` | ожидает |
| B3-D08 | low | N-A | Backpressure слабее заявленного (unbounded lifecycle channel) | ожидает |
| B3-D09 | low | N-A | `InMemoryOutboxStore` хранит все записи; полный скан на каждый claim | ожидает |
| B3-D10 | low | TG-SILENT | Outbox reschedule без бюджета попыток (бесконечная передоставка) | ожидает |
| B3-D11 | low | N-A | Пробелы редакции токена вне `From<reqwest::Error>` | ожидает |
| B3-D12 | low | N-A | Потеря source() на границе outbox worker | ожидает |
| B3-D13 | low | CONSISTENT | Локальные Bot API downloads несогласованы; сетевой путь без flush (TG документирует local file-path/URI) | ожидает |
| B3-D14 | low | N-A | Clone/аллокации на hot-path адаптора/шедулера/envelope | ожидает |
| B3-D15 | low | N-A | Предположения workers-target нигде не enforced типами | ожидает |
| B3-D16 | low | N-A | Публичные конструкторы паникуют на env/TLS/proxy | ожидает |
| B3-D17 | low | TG-SILENT | Штрафы `RetryAfter` всегда следуют scope запроса (TG обещает только секунды) | ожидает |

## B6 — listeners / utils / drafter (13)

| ID | Sev | TG-вердикт | Кандидат | Решение |
|---|---|---|---|---|
| B6-D01 | medium | CONSISTENT | Webhook без `secret_token` принимает любые POST (`None` vs `None` проходит). TG: секрет опционален, header только «if specified» — безопасный дефолт решает teloxide | ожидает |
| B6-D02 | low | TG-SILENT | Сравнение секрета не constant-time (FIXME в исходниках) | ожидает |
| B6-D03 | low | TG-SILENT | Лимит тела webhook — неявный дефолт axum (2 MiB), не документирован | ожидает |
| B6-D04 | low | CONSISTENT | Detached spawned server (`expect`); delete-on-stop может теряться | ожидает |
| B6-D05 | low | TG-SILENT | Валидация `PollingBuilder::limit` обходится через публичные поля (TG принимает limit 1–100) | ожидает |
| B6-D06 | low | TG-SILENT | Публичные поля `webhooks::Options` обходят валидацию секрета/диапазона/пути | ожидает |
| B6-D07 | low | TG-SILENT | `hint_allowed_updates` расходится polling vs webhooks (TG документирует allowed_updates для обоих методов; client hint API — teloxide) | ожидает |
| B6-D08 | low | N-A | Отменённый dispatch оставляет `ShutdownToken` не-idle; повторный dispatch паникует | ожидает |
| B6-D09 | low | N-A | Дублирование commit/finish в drafter (~375 строк каждая) | ожидает |
| B6-D10 | low | N-A | Каскад mutex-poison в drafter; контракты паники колбэков не задокументированы | ожидает |
| B6-D11 | low | N-A | Snapshot в drafter берётся/клонируется дважды; пользовательский `snapshot()` может расходиться | ожидает |
| B6-D12 | low | N-A | Rate limiter: unbounded waiters, O(n) пересканирования, yield-spin | ожидает |
| B6-D13 | info | N-A | Дубли хелперов; мёртвая поверхность фичи `webhooks` | ожидает |

## B9 — formal / CI / тесты (13) — все N-A (процесс)

B9-D01 (high) формальный гейт доказывает только существующие обязательства ·
B9-D02 (medium) `ci-pass` исключает формальный гейт · B9-D03 (medium)
path-фильтры пропускают джобы · B9-D04 (medium) плавающие версии тулчейнов ·
B9-D05 (medium) тестирование только Linux · B9-D06 (medium) mutation/fuzz
advisory на `next` · B9-D07 (low) MSRV step — no-op · B9-D08 (medium)
хардкод списка axiom-аудита · B9-D09 (low) устаревшие счётчики в
docs/testing.md · B9-D10 (low) `just ci` преувеличивает · B9-D11 (low)
сервисные тесты молча ignored локально · B9-D12 (low) guidance-only PR
пропускают формальный гейт · B9-D13 (low) тривиальные constant-equality
доказательства раздувают счётчики. **Все: ожидают.**

## DOC-01 (low, N-A)

`missing_docs` deny закомментирован в `crates/teloxide-core/src/lib.rs:80`.
**Ожидает.**

## Сверка с PR (проверено 14.12.2026 по origin/next + открытым PR)

База аудита `00e24f93` отстаёт от `origin/next` на **110 коммитов**. Смерженные
PR #766–#775 и открытый PR #776 сверены с кандидатами по коду `origin/next`
(не только по заголовкам):

| Кандидаты | Статус по PR |
|---|---|
| B6-D01 webhook secret `None` | **Всё ещё в origin/next** — `axum.rs:325-326` идентичны (сравнение + FIXME constant-time). PR не исправляет |
| B6-D02 constant-time | **Всё ещё в origin/next** (та же FIXME-строка) |
| B6-D05 polling limit bypass | **Частично закрыт смерженным #766** — есть `validate_polling_limit`, `PollingConfigError`, `try_build()` в origin/next (`polling.rs:102,180,195,235`), но поле `pub limit` осталось публичным (`polling.rs:60`); остаточный вопрос открыт |
| B6-D08 shutdown-token panic | Текст паники всё ещё в origin/next (`shutdown_token.rs:140`); смерженный #771 изменил cancellation вокруг, саму state machine токена — нет |
| B3-D01/D02 stall/FIFO шедулера | **Переструктурирован смерженным #770** (scheduler.rs сильно изменён + новые Lean-доказательства `OutboundScheduler`), но `promote_reservations` в origin/next всё ещё продвигает одну голову за тик, `BLOCKED_FOREVER_DELAY` на месте. НЕ перепроверен — нужен ре-аудит на новой базе до заявления «исправлено» |
| B3-D14 hot-path clones | Частично: смерженный #721 забоксировал `AcquireInner`; #728 (открыт) убирает no-op drop в outbox. Остаток не оценён |
| B6-D09/D11 drafter | Открытый PR #776 («typed Drafter terminal outcomes») и смерженные #731/#760/#772 трогают соседний drafter-код; пересечение не оценено |
| B9-D02/D12 CI scope | Открытый PR #740 замеряет runner агрегатного гейта; полнота формального гейта (B9-D01) PR не имеет |
| Все прочие кандидаты | Смерженного/открытого PR, их закрывающего, не найдено (проверка по заголовкам + коду origin/next) |

Также отмечено, **не PR**: в основном checkout лежит незакоммиченная локальная
работа, трогающая `polling.rs`, `webhooks.rs`, `axum.rs`, dispatcher/dialogue/
storage. Она может пересекаться с кандидатами B6; сохранена нетронутой и как
исправление не засчитывалась.

## B1 — teloxide-core types (23) — добавлены 14.12.2026, сверены с TG

Факты TG: типы эволюционируют через changelog Bot API (новые типы/варианты
появляются регулярно); «Optional fields may not be returned when irrelevant»;
«It is safe to use 32-bit signed integers for storing all Integer fields
unless otherwise noted»; entity offsets — UTF-16 code units (страница
MessageEntity получена). Батч исполнил `cargo test -p teloxide-core --lib --
types::` → 405 passed.

| ID | Sev | TG-вердикт | Кандидат | Статус по PR | Решение |
|---|---|---|---|---|---|
| B1-D01 | high | TG-SILENT (TG добавляет дискриминаторы со временем; обещания толерантности в доке нет) | 34/35 tagged enum без Unknown-fallback; новое TG-значение ломает декодирование всего объекта | Всё ещё в origin/next (29 файлов `serde(tag)`, Unknown только в 4; spot-check) | ожидает |
| B1-D02 | medium | TG-SILENT | Отклонение дубликатов ключей только на UniqueJsonValue-путях | Открытый PR #741 касается границы маркера UniqueJsonValue | ожидает |
| B1-D03 | medium | TG-SILENT | Unknown-поля молча теряются; preservation частичная | PR не найден | ожидает |
| B1-D04 | medium | TG-SILENT | Числовые диапазоны enforced несогласованно | PR не найден | ожидает |
| B1-D05 | medium | TG-SILENT | URL-хелперы от username паникуют/инъектят | **Всё ещё в origin/next** (`user.rs:70 parse().unwrap()`, spot-check) | ожидает |
| B1-D06 | medium | TG-SILENT | Отсутствующий MessageOrigin.date → epoch 1970 молча | PR не найден | ожидает |
| B1-D07 | medium | TG-SILENT | Конфликты legacy-форм InputMessageContent не разрешаются | PR не найден | ожидает |
| B1-D08 | medium | N-A | JSON-центричные декодеры; зависимость от приватного маркера Number в serde_json | Открытый PR #741 рядом | ожидает |
| B1-D09 | medium | TG-SILENT (TG лимитирует upload, напр. 50 MB multipart; буферизация клиента — локальная политика) | Shared-reader InputFile буферизует без лимита в RAM | Открытые PR #754/#739 касаются InputFile/multipart | ожидает |
| B1-D10 | medium | TG-SILENT | Attach-id нестабилен между pre-init клонами | Открытый PR #754 рядом | ожидает |
| B1-D11 | medium | CONSISTENT (новые entity kind появляются в эволюции TG; lossy Unknown — выбор teloxide) | Round-trip Unknown-сущности уничтожает tag+поля | PR не найден | ожидает |
| B1-D12 | low | N-A | Буферизация всего payload; offset map на каждый вызов | PR не найден | ожидает |
| B1-D13 | low | N-A | `large_enum_variant` подавлен; boxing несогласованен | **Открытая серия boxing PR #717–#725, #718–#720, #724 пересекается напрямую** | ожидает |
| B1-D14 | low | N-A | Мёртвый `to_bot_api` под `allow(unused)` | PR не найден | ожидает |
| B1-D15 | low | N-A | `#[path]`-модули вне дерева types.rs | PR не найден | ожидает |
| B1-D16 | low | N-A | 15 нетриажированных TODO/FIXME; stale comment про schema.ron | PR не найден | ожидает |
| B1-D17 | low | N-A | Опечатка «timestump», запинена тестом | PR не найден | ожидает |
| B1-D18 | low | N-A | JsonSchema только под cfg(test) | PR не найден | ожидает |
| B1-D19 | low | TG-SILENT | Ни одного #[non_exhaustive]; compat-решение не зафиксировано | PR не найден | ожидает |
| B1-D20 | low | N-A | Hot-path глубокие clone вместо borrow | Смерженный #742 (borrowed accessors TransactionPartnerUserKind) пересекает одно место | ожидает |
| B1-D21 | low | N-A | Debug у Error(Value) печатает полный payload | PR не найден | ожидает |
| B1-D22 | low | TG-SILENT | `ChatId::to_bare` угадывает типы вне диапазонов | PR не найден | ожидает |
| B1-D23 | low | N-A | Таблица rich-text на 28 вариантов в 4 ручных списках | PR не найден | ожидает |

## B7 — teloxide-storage (15) — индивидуальные досье

Формат: класс · severity · база `00e24f93` · локация · repro · нарушенный
контракт · TG-раздел (dialogue storage внутренний — раздела Bot API нет) ·
upstream (V2 — fork-new) · статус origin/next+PR · фикс+альтернативы ·
влияние · ревью. Батч прогнал lib-тесты 40/40 PASS, воспроизвёл D01/D02/D05
пробами (удалены).

### B7-D01 — BUG · high
- Локация: `sqlite_v2.rs`, `postgres_v2.rs` (сырой `BEGIN` в Tx).
- Repro: begin → drop без commit/rollback → второй `begin()` падает, write-lock удерживается (проба батча).
- Контракт: дропнутая транзакция обязана вернуть соединение в пул чистым.
- origin/next: **присутствует** — `BEGIN IMMEDIATE` на `60ef6e74` в `sqlite_v2.rs:429`.
- Фикс: `sqlx::Transaction` (drop = rollback в пул). Альтернатива: guard с rollback-on-drop. Влияние: API без изменений.
- Ревью: запущено (B7-reviewer).

### B7-D02 — BUG · medium
- Локация: autocommit lease acquire SQLite/PG.
- Repro: `ttl=Duration::MAX` → паника `Instant::now()+ttl` *после* записи lease; следующий acquire видит fencing=2 (проба).
- Контракт: acquire атомарен (all-or-nothing).
- origin/next: **присутствует** (`sqlite_v2.rs:367`).
- Фикс: `checked_add` до записи или saturating expiry. Влияние: только абсурдные TTL.
- Ревью: запущено.

### B7-D03 — SPEC_VIOLATION · medium
- Локация: V2 transactional backends.
- Repro: op через stale handle после commit ведёт себя по-разному на бэкендах; in-flight ops могут выполниться после commit.
- Контракт: единый V2 transaction contract.
- Фикс: общий conformance-набор на все Tx-бэкенды. Альтернатива: задокументировать расхождения.
- Ревью: запущено.

### B7-D04 — BUG · medium
- Локация: legacy `redis_storage.rs` remove_dialogue — `unreachable!` + индексация без проверки → паника вместо StorageError.
- Фикс: checked parsing с `StorageError`. Ревью: запущено.

### B7-D05 — BUG · medium
- Локация: обработка путей SQLite.
- Repro: `file:probe3?mode=memory` молча создаёт буквальный файл (проба); URI-параметры игнорируются.
- origin/next: grep не нашёл `file:` — **неопределённо, нужна перепроверка** (ревьюер B7 разберётся по коду).
- Фикс: проксировать `file:` в sqlx URI или громко отклонять. Влияние: ломает буквальные `file:` имена файлов (маловероятно).
- Ревью: запущено.

### B7-D06 — ARCHITECTURE · medium
- Локация: V2 versioned store. Tombstones/поколения растут без GC/compaction — контракта жизненного цикла retention нет.
- Фикс: ограниченное удержание + `compact()` API (additive). Альтернатива: задокументировать как принятую цену.
- Ревью: запущено.

### B7-D07 — SECURITY · medium
- Локация: `StorageError`. Мёртвые `NotFound`/`LeaseLost`; server-detail течёт в `Backend` несогласованно.
- Фикс: подключить или удалить варианты (удаление = breaking); единая санитизация. Ревью: запущено.

### B7-D08 — BUG · low
- Локация: `redis_v2.rs` парсинг ответов — паники на коротких массивах, тихие дефолты при ошибках чисел. Фикс: checked conversions. Ревью: запущено.

### B7-D09 — ARCHITECTURE · low
- Локация: lease expiry распределённых бэкендов — сравнение клиентских часов при skew.
- Фикс: серверное время (`now()` БД / Redis TIME) или документирование single-clock допущения. Цена: лишний round-trip vs бесплатно.
- Ревью: запущено.

### B7-D10 — CODE_SMELL · low
- Локация: дубли autocommit/Tx по бэкендам уже расходятся (нарушение one-owner invariant). Фикс: общий скелет поверх backend-ops трейта или conformance-набор (B7-D03). Ревью: запущено.

### B7-D11 — SECURITY · low
- Локация: InMem tokens/leases — подделываемые строковые токены, fencing с 0, семантика по бэкендам несогласована.
- Фикс: непрозрачный тип токена, единая генерация; задокументировать границу доверия. Влияние: формат токенов может ломать сохранённые lease.
- Ревью: запущено.

### B7-D12 — CODE_SMELL · low
- Локация: features крейта. Мёртвая legacy `sqlx`; cloudflare-фича молча no-op вне emscripten.
- Фикс: cfg-guard/`compile_error!` вне цели; deprecate-or-remove `sqlx` алиас (удаление — breaking). Пересечение с merged #764 не оценено. Ревью: запущено.

### B7-D13 — ARCHITECTURE · low
- Локация: V2 put/serializer входы без лимитов размеров на всех бэкендах.
- Фикс: документированный cap до записи. Влияние: ранее пропускавшиеся huge-значения начнут отклоняться.
- Ревью: запущено.

### B7-D14 — ARCHITECTURE · low
- Локация: pool/timeout конфигурация по бэкендам неявна и расходится молча. Фикс: builder-опции с задокументированными дефолтами (additive). Ревью: запущено.

### B7-D15 — BUG · low
- Локация: тест `inmem_capabilities_are_honest` падает на bare wasm32. Фикс: cfg-gate или ассерт wasm-истины. Ревью: запущено.

## B3R — пропущенное B3, найдено ревью (3)

### B3R-01 — BUG · medium
- Локация: outbound RetryAfter (`Seconds(u32)`, ~136 лет). Repro: серверный RetryAfter около u32 max морозит scope на ~136 лет без клампа. TG: `retry_after` — advisory, верхнего обещания нет; кламп — политика клиента. Фикс: документированный максимум штрафа + метрика. Ревью: найден ревьюером.

### B3R-02 — SECURITY · medium
- Локация: `bot/download.rs:63-78`. Repro: local Bot API возвращает абсолютный путь вне разрешённых корней → клиент копирует любой путь. TG: Local Bot API документирует absolute `file_path` — containment обязанность клиента. Фикс: canonicalize + prefix-check корней. Ревью: найден ревьюером.

### B3R-03 — BUG · medium
- Локация: `outbox.rs:389` heartbeat — непроверенный `Instant + renew_period`, overflow-паника. Фикс: `checked_add`/кламп периода. Ревью: найден ревьюером.

## B9R — пропущенное B9, найдено ревью (8)

### B9R-01 — ARCHITECTURE · medium
- Локация: `downstream-compat.yml:22` — мутабельный `ref=main`, compile-only, `continue-on-error` прячет падения. Фикс: запинить SHA, убрать continue-on-error или сделать видимым. CI-only. Ревью: найден ревьюером; координатор подтвердил строку :22.

### B9R-02 — ARCHITECTURE · medium
- Локация: `release-package-preflight.yml` — `--list` только для 4/8 крейтов, архив не строится. Фикс: все publishable крейты из метаданных workspace + сборка архива. Ревью: найден ревьюером.

### B9R-03 — SECURITY · medium
- Локация: сохранение Rust-cache из PR без guard'а (Lake-кэш защищён: только зелёный push в `next`). Путь отравления не оценён. Фикс: аудит или ограничение save не-PR событиями. Ревью: найден ревьюером.

### B9R-04 — CODE_SMELL · low
- Нет CODEOWNERS (координатор подтвердил отсутствие); gate-скрипты исполнимы из PR. Фикс: CODEOWNERS для workflows/scripts/verification. Ревью: найден ревьюером.

### B9R-05 — CODE_SMELL · low
- Нет `timeout-minutes` в `ci.yml` (grep координатора: 0). Фикс: явные таймауты по джобам. Ревью: найден ревьюером.

### B9R-06 — ARCHITECTURE · low
- Fuzz corpus не персистится между CI-запусками. Фикс: persisted corpus artifacts по расписанию. Ревью: найден ревьюером.

### B9R-07 — ARCHITECTURE · low
- Пробелы `merge_group`/master-push покрытия. Фикс: задокументировать или добавить ноги. Ревью: найден ревьюером.

### B9R-08 — ARCHITECTURE · low
- `--each-feature` только для teloxide-core (check-only). Фикс: расширить или сузить заявленную матрицу. Ревью: найден ревьюером.

## B2 — payloads / requests / adaptors (14)

> Ревью завершено (B2-review.md, на `60ef6e74`): 8 confirmed (D02, D05, D06,
> D07, D08, D09, D11, D14), 6 corrected (D01 раскол подтверждён; D03 → low;
> D04 второй пустой-edit сиблинг; D05 depth-cap недостаточен — Drop/Clone тоже
> рекурсивны, плюс пропущенный `validate_rich_button_label`; D10 механизм:
> удерживается `on_queue_full`, не `last_queue_full`; D12/D13 как заметки),
> 0 refuted. Тесты ревьюера PASS; deep-recursion и !Send пробы NOT RUN.

### B2-D01 — SPEC_VIOLATION · high
- Локация: `payloads/replace_sticker_in_set.rs:9`, `payloads/edit_ephemeral_message_media.rs:8`, `bot/api.rs:1357,2209` (база).
- Repro: новый файл через `replace_sticker_in_set` уходит JSON с висячим `attach://` без multipart-части.
- Контракт: каждый `MultipartPayload` обязан быть достижим как `MultipartRequest` через `Bot`; TG: `application/json` «except for uploading files».
- origin/next: **ReplaceStickerInSet исправлен** (`MultipartRequest`, :1357, коммит `3c3194a7`); **EditEphemeralMessageMedia всё ещё JsonRequest** (:2209). IR multipart:true, override `multipart=[media]`, сиблинг Multipart — запрета загрузки нет. Фикс `bbe767ac` существует, но не предок `60ef6e74` (потерян при ребейзе). Ревью: **confirmed**.
- Фикс: применить `bbe767ac` + enumeration-тест по всем 32 MultipartPayload (ровно 1 mismatch). Влияние: assoc-type — breaking для downstream exhaustive matches.

### B2-D02 — BUG · medium
- Локация: `adaptors/parse_mode.rs:64-82,139-177`; контракт `requests/request.rs:67-76`.
- Repro: `send_ref()` клонирует весь запрос; `.erase().parse_mode()` может не компилироваться (`ErasedRequest: !Clone`).
- origin/next: `self.clone().send()` присутствует (перепроверено). Ревью: **confirmed** (конкурентный фикс ломает запиненный тестом контракт `bot_api_10_4_integration.rs:564-591`).
- Фикс: применять дефолт при конструировании в макросе или shared-interior send_ref; минимум — документировать. Влияние: смена семантики explicit entities требует решения.

### B2-D03 — BUG · low (скорректировано с medium)
- Локация: `adaptors/cache_me.rs:31-37,102-116`.
- Repro: после `log_out`/`close` закэшированный `Me` отдаётся без сети (отозванный токен маскируется).
- TG: `logOut`/`close` инвалидируют токен на сервере. Ревью: confirmed, аудит полей закрыл вопрос — остались только log_out/close.
- Фикс: `InvalidateMeRequest` для log_out/close + тесты. Влияние: корректная инвалидация.

### B2-D04 — SPEC_VIOLATION · medium
- Локация: `requests/validation.rs:849-855,935-953`; хуки 24/205 payload.
- Repro: `send_message` с 5000 символами проходит локально, отказ только от Telegram; пустой `EditMessageText` без rich → Ok (плюс второй пустой-edit сиблинг `validation.rs:857-863` по ревью).
- TG: `sendMessage.text` 1–4096 после entities parsing. Ревью: **confirmed**.
- Фикс: декларативная таблица ограничений в IR (длины/диапазоны/счётчики). Влияние: локальные типизированные ошибки вместо серверных.

### B2-D05 — BUG · medium
- Локация: `requests/validation.rs:360-530,573-681,1090-1118`.
- Repro: глубокая вложенность `RichText::List` (итеративно) → stack overflow (abort) в `validate()` до stacker-guarded сериализации.
- origin/next: токена `depth` нет (перепроверено). Ревью: **confirmed + расширен** (depth-cap недостаточен: Drop/Clone рекурсивны; пропущен `validate_rich_button_label`).
- Фикс: budget глубины + структурированная ошибка; рассмотреть и рекурсию Drop/Clone. Влияние: глубокие payload у границы начнут отклоняться.

### B2-D06 — ARCHITECTURE · medium
- Локация: `adaptors/erased.rs` (2995 строк, тройное перечисление 205 методов).
- Repro: `ErasedRequester` нельзя перенести между tokio-задачами даже при Send+Sync внутреннем боте; юнит-тестов в файле нет.
- Ревью: **confirmed**. Фикс: генерация trait+impl из схемы; Send+Sync bounds (breaking) или документирование.

### B2-D07 — BUG · low
- Локация: `adaptors/parse_mode.rs:349,461-479`. `AnswerGuestQuery` исключён из DefaultParseMode без причины и без теста-пина, в отличие от сиблингов. Ревью: **confirmed**. Фикс: обернуть как сиблингов или задокументировать+тестировать исключение (видимое изменение рендеринга — требуется решение).

### B2-D08 — BUG · low
- Локация: `adaptors/cache_me.rs:99,328,359-368`. `HasPayload` возвращает dummy `GetMe::new()`, не связанный с реальным запросом (латентно: GetMe сейчас без полей). Ревью: **confirmed**. Фикс: делегировать во внутренний запрос как `InvalidateMeRequest`.

### B2-D09 — BUG · low
- Локация: `adaptors/throttle_compat/request.rs:246-307`, дефолт `settings.rs:94`. Retry безлимитен по умолчанию; смерть актора → прямая отправка без троттлинга (документированная legacy). Ревью: **confirmed**. Фикс: opt-in max attempts/backoff; метрика fallback'а.

### B2-D10 — BUG · low
- Локация: `adaptors/cache_me.rs:71,341,350,497`; `throttle_compat.rs:322-483`.
- Repro: паника в пользовательском `on_queue_full` под мьютексом → poison-каскад. Ревью: **corrected** — `last_queue_full` при колбэке не удерживается (`throttle_compat.rs:431-441`), удерживается `on_queue_full` (`:444`); ядро стоит.
- Фикс: колбэк после дропа guard'ов; poison recovery.

### B2-D11 — DOC · low
- Локация: `requests/request.rs:105-131`; `Cargo.toml:43` vecrem; `throttle_compat.rs:9-12`. Мёртвые закомментированные Either impl (HasPayload при этом живой — асимметрия); фича `vecrem` без cfg-использования; «25 методов» при фактических 27. Ревью: **confirmed**. Фикс: удалить/реализовать, deprecate vecrem, исправить счётчики.

### B2-D12 — ARCHITECTURE · info
- Локация: алиасы TG (`get_chat_member_count(s)`, kick/ban) дублируются в каждом адапторе. Зеркало upstream API; цена поддержки, не дефект корректности. Ревью: **confirmed как заметка**. Фикс не рекомендуется.

### B2-D13 — SECURITY · low
- Локация: `adaptors/trace.rs:25,343-352`; `payloads/set_webhook.rs:37-38`. Verbose-трейс печатает `secret_token` полностью; ревью расширило: также `provider_token` (B2R-03). Ревью: **confirmed**. Фикс: редакция credential-полей в verbose-форматтере.

### B2-D14 — BUG · low
- Локация: `requests/multipart.rs:84-106` vs `json.rs:83-95`. Bounds Deref у MultipartRequest строже, чем у JsonRequest (асимметрия API). Ревью: **confirmed**. Фикс: выровнять с HasPayload или задокументировать.

## B2R — пропущенное B2, найдено ревью (3)

### B2R-01 — SPEC_VIOLATION · high
- Локация: `validation.rs:795`; `bot/api.rs:2188`; MultipartPayload impl отсутствует вовсе.
- Repro: `EditEphemeralMessageText` с локальным файлом в rich media → висячий `attach://` и **нет workaround** (Inline/Draft корректно запрещают загрузки `:788-794`).
- Фикс: реализовать MultipartPayload+маппинг (покрывается enumeration-тестом B2-D01) или запретить загрузки в валидации. Ревью: найден ревьюером.

### B2R-02 — BUG · low
- `RetryAfter=0` → плотный бесконечный retry-цикл (усилитель B2-D09). Фикс: минимальный пол backoff. Ревью: найден ревьюером.

### B2R-03 — SECURITY · low
- Verbose-trace печатает также `provider_token` (`send_invoice.rs:44`, `create_invoice_link.rs:36`). Фикс: редакция credential-полей. Ревью: найден ревьюером.

## B5 — dispatching (18)

> Ревью завершено (B5-review.md, на `60ef6e74`): 13 confirmed, 4 corrected
> (D02 триггер уже; D04 брикинг есть, detach-окна закрыты #771/#774; D09 join
> сделан #774; D13 ctrl-c теперь принадлежит диспетчеру), **D08 опровергнут**
> (исправлен: `try_worker_queue_size`), +B5R-01…05. Тесты ревьюера PASS.

### B5-D01 — ARCHITECTURE · high
- Локация: `dispatcher.rs:1176` `for_each_concurrent(None, …)`.
- Repro: всплеск 10k апдейтов → безлимитные конкурентные задачи хендлеров; глобальный предел только opt-in фичей `update-queue-limit`, не в `full` (и без настроенного лимита тоже не ограничивает — уточнение ревью).
- Контракт: ограниченная конкурентность/backpressure. origin/next: **присутствует**. Ревью: **confirmed**.
- Фикс: конечный дефолт параллелизма или включить лимит в `full` + документировать.

### B5-D02 — BUG · medium
- Апдейты в канале мёртвого воркера молча теряются и могут обгоняться (нарушение per-key FIFO). Ревью: **corrected** — триггер уже (contained-panic почти недостижим снаружи).
- Фикс: детект смерти воркера + drain/requeue преемнику.

### B5-D03 — BUG · medium
- Нет таймаута хендлера и grace shutdown: зависший хендлер вешает ключ → цикл → shutdown навсегда. Ревью: **confirmed**.
- Фикс: timeout хендлера (opt) + дедлайн grace с абортом задач.

### B5-D04 — BUG · medium
- Отмена dispatch-future «кирпичит» Dispatcher: токен не в Idle, повторный dispatch паникует, воркеры detached (тот же корень, что B6-D08). Ревью: **corrected** (брикинг подтверждён — нет Drop у Dispatcher `dispatcher.rs:431-463`; detach-окна send/ctrlc/idle-cleanup закрыты #771/#774).
- Фикс: Drop/reset guard в Idle; JoinSet задач с абортом при дропе.

### B5-D05 — SECURITY · medium
- Дефолтные logging handlers печатают полные payload апдейтов (текст, чат, пользователь) в логи. Ревью: **confirmed**.
- Фикс: суммирующее дефолтное логирование (id/виды/счётчики), verbose — opt-in.

### B5-D06 — BUG · medium
- Часть путей дропа (паника дистрибуции, карантин malformed, ошибки dialogue storage) не доходит до error policies — маскируется как unhandled/молчание. Ревью: **confirmed**.
- Фикс: все пути дропа через on_error с типизированной причиной.

### B5-D07 — SPEC_VIOLATION · medium
- Порядок молча зависит от совпадения кастомного distribution key с dialogue key: при расхождении один dialogue обрабатывают два воркера конкурентно. Ревью: **confirmed**.
- Фикс: один источник ключей или документирование + debug-assert равенства.

### B5-D08 — FALSE_POSITIVE (исправлено) · low
- Исходно: `worker_queue_size(0)` принимался и паниковал в loop. Ревью: **опровергнут** — `config_limits.rs:3-5`, `try_worker_queue_size` (`dispatcher.rs:170-179`), тесты проходят на `60ef6e74`. Исключён из очереди исправлений.

### B5-D09 — ARCHITECTURE · low
- Удержание idle-воркеров по монотонному историческому пику; cleanup stale-пригоден, последовательные await в loop. Ревью: **corrected** (конкурентный join сделан в #774; monotonic peak и Relaxed-рейс остались).
- Фикс: затухающая метрика удержания; cleanup вне loop.

### B5-D10 — BUG · low
- Публичный `get_or_default` может вернуть иное значение, чем сохранил (Lean доказан только на u64 instance — граница B9). Ревью: **confirmed**.
- Фикс: store-then-readback или доказательство generic instance + тест с не-u64 D.

### B5-D11 — SPEC_VIOLATION · medium
- Атомарность `enter` зависит от бэкенда: conditional recover есть только у SQLite (`sqlite_storage.rs:198-383`); Redis/Postgres даже не классифицируют decode-ошибки. `dialogue.rs` байт-в-байт неизменён; #774 snapshots (`in_mem_storage.rs:76-87`) `enter` не меняют. Ревью: **confirmed с матрицей**.
- Фикс: startup capability check по бэкенду; undecodable → ошибка, не зависание.

### B5-D12 — BUG · low
- Паники в error_handler/default_handler мисклассифицируются как паники хендлеров. Ревью: **confirmed**. Фикс: catch_unwind по фазам с тегом источника.

### B5-D13 — BUG · low
- Утечка ctrl-c задачи на каждый построенный dispatcher. Ревью: **corrected** — задача теперь принадлежит диспетчеру и абортится при дропе; остался тихий `expect` на `:1021` (см. также B5R-02).

### B5-D14 — BUG · low
- Bootstrap паники (`expect` в `dispatch_with_listener`) + молчаливые перезаписи зависимостей Me/Bot. Ревью: **confirmed**.
- Фикс: fallible bootstrap; документированный приоритет инъекции без перезаписи.

### B5-D15 — PERFORMANCE · low
- Клон DependencyMap на каждый апдейт; подписка watch на итерацию; клоны значений фильтров. Ревью: **confirmed**.
- Фикс: Arc-share DependencyMap; вынос подписки. Требуются замеры до/после.

### B5-D16 — DOC · low
- Stale доки и мёртвая поверхность (`stack_size`, TODO, непрозрачный `DefaultKey`, cloudflare/turso без re-export). Ревью: **confirmed**.

### B5-D17 — BUG · low
- Backoff без jitter; ретраи синхронизированы между поллерами (thundering herd на 429). На `60ef6e74` jitter отсутствует (перепроверено). Ревью: **confirmed**.
- Фикс: full jitter.

### B5-D18 — BUG · low
- `LoggingErrorHandler` логирует eager, до poll future (логи для никогда не дождавшихся ошибок / дубли при отмене). Ревью: **confirmed**. Фикс: лог внутри poll.

## B5R — пропущенное B5, найдено ревью (5, все low)

### B5R-01 — ARCHITECTURE · low
- Path-dependent семантика отмены воркеров после #771/#774: idle-cleanup абортит, shutdown-drain на хосте detach'ит, Emscripten абортит везде; abort busy-воркера в receive-window без репорта. Фикс: единая документированная политика отмены по фазам + репортинг.

### B5R-02 — BUG · low
- Ctrl-C спавнится в `build()` (`dispatcher.rs:408-410,1019`) и паникует вне рантайма. Фикс: спавн при старте dispatch или fallible build.

### B5R-03 — BUG · low
- Апдейты `business_connection` не попадают ни в ordering, ни в dialogue (`distribution.rs:34-36`, `get_chat_id.rs:23-27`), недокументировано. Фикс: маршрутизировать явно или задокументировать исключение.

### B5R-04 — BUG · low
- Паникующий waker в новом `stop.rs:62-71` теряет wakeup'ы и может убить dispatch loop (`:641`). Фикс: catch_unwind вокруг waker.

### B5R-05 — ARCHITECTURE · low
- Безлимитный `mem::forget` неизвестных panic payload'ов (`dispatcher.rs:1320-1322`) без метрики. Фикс: ограниченный forget со счётчиком.

## B4 — codegen / serde_multipart (15)

> Ревью завершено (B4-review.md, на `60ef6e74`): **0 опровергнутых**.
> Confirmed: D01–D04, D06–D08, D13, D15; extended: D05, D09, D12, D14.
> **Corrected: D10** (фолбэки реальны, но в основном fail-loud через другие
> гейты; по-настоящему тихи только tg_category/версия) и **D11** (подтеза о
> BCI неверна: workaround только в `local_macros.rs`-копии и недостижим;
> `is_multipart_param` вообще никогда не вызывается). Новые B4R-01…06.
> Тесты ревьюера PASS (serde_multipart теперь 33).

### B4-D01 — CODE_SMELL · medium
- Локация: `serde_multipart/mod.rs:13-15`; `unserializers.rs:1-3`; `unserializers/input_file.rs:107`.
- Repro: модуль `unserializers` не объявлен; `bytes.rs`/`string.rs` отсутствуют; макрос `forward_to_unsuported_ty!` не определён нигде; тест мёртв. Ревью усилило: тест скомпилирован против старого enum-shape `InputFile`, текущий — struct с приватным `InnerFile` → «восстановить» нельзя, только удалить (deletion only sane option).
- origin/next: перепроверено — не объявлен, файлы на диске (осиротевший).
- Фикс: удалить оба файла или восстановить полностью с тестами. Ревью: **confirmed**.

### B4-D02 — BUG · medium
- Локация: `serde_multipart/mod.rs:50-65`; `serializers.rs:310-493`; `types/input_file.rs:575-593`.
- Repro: shared-reader `InputFile` над медленным/бесконечным ридером материализует весь стрим в RAM при конструировании формы — до любого транспорта и его таймаутов.
- Тот же корень, что B1-D09 (одна единица фикса). Ревью: **confirmed** (severity держится на shared-reader пути).
- Фикс: явные лимиты до аллокации с типизированной ошибкой.

### B4-D03 — SPEC_VIOLATION · medium
- Локация: `serde_multipart/mod.rs:108-115`; запинено `integration_tests.rs:928-951` (на новой базе).
- Repro: один post-init клон дважды в payload → две части с одним именем `attach://` в одной форме; оракулы тестов противоречат друг другу (одни запрещают дубли, другой благословляет).
- Контракт: wire-runbook «exactly one intended multipart part named `<id>`» (`docs/development/wire.md:15`). TG о дублях молчит (TG-SILENT по деталям) — нарушен собственный инвариант репо. Ревью: **confirmed** (server semantics неизвестна — блокер выбора dedup vs документирование).

### B4-D04 — ARCHITECTURE · medium
- Локация: `serde_multipart/mod.rs:33-47`.
- Repro: ручная траверсаль пропускает поле → `attach://` без части (или orphan part); ловится только per-payload тестами, не кодом. Ревью: **confirmed** (живого расхождения в текущих траверсалях не нашёл; риск — новое поле на существующей структуре).
- Фикс: runtime/debug-сверка multiset(idval) == multiset(attach ids).

### B4-D05 — SPEC_VIOLATION · medium
- Локация: `ron_check.rs:414-440,722-739`; `rust_types_check_codegen.rs:1559-1669`.
- Repro: потеря string-enum метода / integer-диапазонов объекта / bool requiredness / union membership в IR → проверки зелёны (запинено тестами «KNOWN GAP #250»). Ревью: **confirmed + extended** (B1 недоучел подпробелы).
- Фикс: трекать каждый pin против DOM-checker'а; до тех пор — заявлять непроверяемые измерения в доках `schema_check.rs`.

### B4-D06 — CODE_SMELL · low
- Локация: `schema_overrides.json` patch_ty (11) vs хардкод `patch.rs:264-320`; JSON не применяется (`schema_from_ir.rs:306-311`), теста эквивалентности нет. Ревью: **confirmed**. Фикс: один авторитетный источник или тест эквивалентности.

### B4-D07 — CODE_SMELL · low
- Локация: `payloads/codegen.rs:1519-1545` (HashSet joins); `rustfmt.toml` без `reorder_imports`. Детерминизм держится на rustfmt-маскировке случайного порядка HashSet. Ревью: **confirmed**. Фикс: BTreeSet + явный `reorder_imports=true`.

### B4-D08 — BUG · low
- Локация: `codegen.rs:72` (presence-check env). Repro: `TELOXIDE_CODEGEN_WRITE=0` тоже включает запись исходников (доки предписывают `=1`). origin/next: присутствует (перепроверено). Ревью: **confirmed**. Фикс: требовать точное значение `"1"`.

### B4-D09 — BUG · low
- Локация: `codegen.rs:146-166` (`min_prefix` паника на префиксных парах; `to_uppercase` на пустой). Repro латентен: пара `chat`+`chat_id` с Into-конверсией заронит генератор. Ревью: **confirmed + extended**. Фикс: возвращать короткую строку при префиксе; юнит-тесты.

### B4-D10 — BUG · low (скорректировано)
- Локация: `schema_from_ir.rs:49-71,280-282,297-298,373,440`. Ревью: **corrected** — фолбэки реальны, но end-to-end в основном fail-loud через другие гейты (паника `api_schema.rs:62`, mismatch в ron_check, непарсящийся rustfmt); по-настоящему тихи только `tg_category` и дефолт версии API.
- Фикс: Err из `generate` для unknown kinds/отсутствующих имён (сигнатура поддерживает).

### B4-D11 — CODE_SMELL · low (скорректировано)
- Локация: мёртвый/дублированный код генератора. Ревью: **corrected** — тезис про BCI неверен (workaround только в `local_macros.rs:2186-2188`, недостижим; в `requester.rs` его нет — см. B4R-03); `is_multipart_param` вообще никогда не вызывается; дубли `to_uppercase`, ~100-строчный алгоритм дважды, расхождение копий уже произошло.
- Фикс: удалить мёртвое (с байт-идентичностью выхода по check-only тестам), вынести хелперы.

### B4-D12 — DOC · low
- Локация: `patch.rs:190-204`; `codegen.rs:123-135`. Doc-патчи молча ломаются при drift; паника `replace_block` пуста (+опечатка «Coulnd't»). Ревью: **confirmed + strengthened** — оба Replace-патча уже мертвы сегодня (B4R-01).
- Фикс: ассерт ровно-одного совпадения; fold-in B4R-01 (кейс цели + эскейпинг).

### B4-D13 — BUG · low
- Локация: `types/input_file.rs:367-377,409-412,561-566`; `errors.rs:47-71`. Ошибки открытия файлов становятся in-stream upload ошибками (ambiguous outcome для ретраев); wasm unsupported-source мисклассифицирован как голый Io → `is_multipart_serialization_error()` врёт. Ревью: **confirmed**. Фикс: eager open при конструировании частей; корректный wrapping wasm-ошибки.

### B4-D14 — CODE_SMELL · low
- Локация: шаблон тестов `rust_types_check_codegen.rs:1025-1162`; `../../rustfmt.toml`. Тесты на упакованном крейте паникуют (нет `tools/`/`docs/` по относительным путям). Ревью: **confirmed + extended**. Фикс: embed через include_str!; поиск workspace root.

### B4-D15 — DOC · low
- Локация: `docs/development/bot-api.md:7-8`; `tools/bot-api-dom/README.md`. Runbook называет удалённые `schema.ron`/`custom_v2.json` источниками истины вопреки AGENTS.md крейта. Ревью: **confirmed**. Фикс: обновить на post-cutover реальность.

## B4R — пропущенное B4, найдено ревью (6)

### B4R-01 — BUG · medium
- Оба `Patch::Replace` уже мертвы: цель `GetFile` vs IR-имя `getFile` (`bot_api_ir.json:7952`); `<token>` в тексте патча уже заэскейплен в `&lt;`; текст `addStickerToSet` в IR отсутствует. Live-инстанс B4-D12. Фикс вместе с D12.

### B4R-02 — SPEC_VIOLATION · medium
- Оба schema-гейта однонаправлены: лишние params/fields и stale override-ключи невидимы. Фикс: двусторонние проверки.

### B4R-03 — CODE_SMELL · low
- Workaround «BCI» мёртв и недостижим; две копии генератора уже разошлись (разные шаблоны + мелкие расхождения типов). Фикс: одна копия алгоритма.

### B4R-04 — BUG · medium
- Checker-side lowering (`api_schema`) имеет собственные тихие фолбэки: malformed object kind молча стирает объект. Фикс: Err вместо фолбэков.

### B4R-05 — SECURITY · medium
- Имена `InputFile` от пользователя попадают в multipart-заголовок `Content-Disposition` с целым CR/LF (probe подтверждён ревьюером, проба удалена) — header injection. Фикс: санитизация/отклонение CR/LF в именах файлов при конструировании частей.

### B4R-06 — CODE_SMELL · low
- `replace_block` не находит маркеры в CRLF-чекауте; нет EOL-пина (`.gitattributes` отсутствует) для сгенерированных файлов. Фикс: EOL-независимый поиск + `.gitattributes`.

## B8 — teloxide-auth (13)

> Ревью: auth 12 confirmed + 1 corrected (D06 смягчён для `revoke_family`); macros 2 confirmed + 4 corrected (в основном исправлены ребазой); moderation 7 + 1 corrected; renderer 5 + 3 corrected; statistics 8 confirmed. Итого 34/9/0. TG: OAuth/OIDC не Bot API (N-A).

### B8-D01 — SECURITY · medium
- Локация: `oidc.rs:132-222`. Repro: враждебный JWKS/token → полный parse+decode до caps (caps после zero-trim); сегменты токена без лимита (в отличие от initData 8 KiB). Фикс: caps до материализации. Ревью: **confirmed**.

### B8-D02 — SECURITY · low
- Локация: `oidc.rs:162-175`. Нет минимума модуля RSA / sanity exponent; скомпрометированный JWKS пинит факторизуемый ключ (митигация: JWKS доверенный). Фикс: минимум бит модуля + нечётный exponent ≥3. Ревью: **confirmed**.

### B8-D03 — SECURITY · low
- Локация: `oidc.rs:274-283`. Trait verify молча пропускает `expected_nonce=None` — nonce-флоу теряет replay binding без ошибки. Фикс: громкая документация трейта или отдельный trait. Ревью: **confirmed**.

### B8-D04 — CODE_SMELL · low
- Локация: `identity.rs:105-116`. `random_token(0)` → пустая строка; побайтовые RNG и hex-String на каждую операцию. Фикс: fill_bytes, единый буфер. Ревью: **confirmed**.

### B8-D05 — PERFORMANCE · medium
- Локация: `oauth.rs:836,1040,1067-1081,1147-1150`. `token_hashes` append-only навсегда; ротация O(n), жизнь семейства O(n²), запись клонируется на каждый CAS retry. Фикс: только живые хэши доступа, prune при ротации. Ревью: **confirmed**.

### B8-D06 — BUG · medium
- Локация: `oauth.rs:846-858,1067-1081`. Ошибки отзыва глотаются (`let _ =`): rotation-path оставляет superseded токен валидным вопреки документации. Ревью: **corrected** — `revoke_family` смягчён проверкой `family.revoked`, rotation-path нет.
- Фикс: propagate или log-and-reconcile + тест на падающем бэкенде.

### B8-D07 — BUG · low
- Локация: `oauth.rs:806-818`. Auth code минтится до take-once CAS → orphan CodeRecord при poll-всплесках (fail-closed, но раздувает стор). Фикс: claim-first по хэшу. Ревью: **confirmed**.

### B8-D08 — BUG · low
- Локация: `oauth.rs:676-705,778-799,1321-1325`. Три записи неатомарно; pending record без expiry → Pending навсегда при краше между записями. Фикс: expiry в pending record. Ревью: **confirmed**.

### B8-D09 — BUG · low
- Локация: `oauth.rs:1135-1180`. Хэши дописываются до insert токенов → висячие хэши/полу-пары при сбое (fail-closed). Фикс: обратный порядок или cleanup. Ревью: **confirmed**.

### B8-D10 — SECURITY · low
- Локация: `axum_adapter.rs:313-322`. «Unreachable» fallback конкатенирует code/state в redirect без кодирования — если достижим, враждебный state инжектит параметры. Фикс: 500 в fallback'е. Ревью: **confirmed**.

### B8-D11 — BUG · low
- Локация: `oauth.rs:68-91,1298-1301`. Issuer не обязан быть absolute/parseable; scope-токены не валидируются (дубли/пробелы проходят). Фикс: parse issuer + валидация scopes. Ревью: **confirmed**.

### B8-D12 — SECURITY · low
- Локация: `error.rs:3-4` vs `:77-78`. Док обещает «never embed stored records», Display встраивает backend error; axum санитизирует, core-потребители в логах текут detail. Фикс: выровнять док или санитизировать в ядре. Ревью: **confirmed**.

### B8-D13 — CODE_SMELL · info
- Локация: `axum_adapter.rs:145-159`, `rmcp_adapter.rs:157-168`. Bearer-парсинг продублирован дословно (дрейф ToOwned); нет RFC6749 Basic auth (подтвердить как intended); PKCE charset строже RFC7636. Ревью: **confirmed**.

## B8 — teloxide-macros (6)

### B8-D14 — BUG · medium
- Локация: `command.rs:56-66`; `command_name.rs:6-8`. Финальный неймспейс после rename не валидируется: дубли, alias==name, коллизии алиасов, пустой rename, пробелы/`@` в именах проходят молча → дубли match-рук. Ревью: **corrected — в основном исправлен ребазой**; остаток B8R-01 (пробы `[foo, foo]`).
- Фикс: карта финальных имён + `compile_error_at` по спанам.

### B8-D15 — BUG · medium
- Локация: `command_enum.rs:55-63`; `command.rs:68-71`. `prefix`/`separator`/`command_separator` без проверок: пустой separator токенизирует посимвольно, `@` в prefix ломает сплит, multichar separator меняет семантику. Ревью: **corrected** — в основном исправлено ребазой; multichar-подтеза **опровергнута как дефект**; остаток B8R-02.
- Фикс: отклонять пустые и `@`/newline значения.

### B8-D16 — DOC · low
- Локация: `command_attr.rs:97,101-127,200-206`; `fields_parse.rs:136-138`. Диагностики бедные: пропущенные валидные ключи в ошибке, безымянная ошибка дубля, `description=` молча склеивается через `\n`, arity-ошибка по бесполезному спану. Ревью: **confirmed**. Фикс: span-aware ошибки.

### B8-D17 — BUG · low
- Локация: `bot_commands.rs:20-30`. Любая ошибка proc-macro-crate маппится в `::teloxide` → каскад unresolved-path вместо одной actionable ошибки. Ревью: **corrected — в основном исправлено ребазой**. Фикс: отдельный compile_error для CrateNotFound.

### B8-D18 — PERFORMANCE · low
- Локация: `bot_commands.rs:210`; `fields_parse.rs:126,150,187`. Generated parse всегда аллоцирует owned args (даже unit-вариантам). Ревью: **corrected — в основном исправлено ребазой** (#732 borrowing приземлился).

### B8-D19 — CODE_SMELL · info
- Локация: `attr.rs:26-34,208-234`. syn-1-era парсер: TODO, закомментированный expect_path, шутливые диагностики (`:shrug:`). Ревью: **confirmed**.

## B8 — teloxide-moderation (8)

### B8-D20 — SPEC_VIOLATION · medium
- Локация: `lib.rs:40-60,396-1008`. `TargetRef::User(-5)` конструируется напрямую (pub-варианты обходят валидацию); исполнители не принимают TargetRef вовсе — сырой i64 доходит до Telegram. Ревью: **confirmed**. Фикс: приватные варианты + конструкторы-only или TargetRef в исполнителях (breaking tightening).

### B8-D21 — BUG · medium
- Локация: `lib.rs:373-379,928-1006`. Дубли target id в батче не отклоняются: два слота pending с разными action id → эффект Telegram дважды, если host store не дедупит внутри prepare-транзакции (обязанность не заявлена). Ревью: **confirmed**. Фикс: отклонять дубли в крейте или документировать обязанность хоста.

### B8-D22 — BUG · medium
- Локация: `lib.rs:714-723,827-836,971-1005`. Ошибки finish в revoke/undo абортят весь батч с Err, теряя исходы уже применённых; restriction executor продолжает. Ревью: **corrected** — restriction тоже абортится на `start_prepared ?`; асимметрия уже, ядро стоит.
- Фикс: единая outcome-carrying семантика частичных сбоев.

### B8-D23 — BUG · medium
- Локация: `lib.rs:962-998`. Окно отмены между start (Processing) и finish: дропнутый future вешает строку в Processing навсегда → redelivery даёт Uncertain вечно; падающий mark_failed лишь логируется. Контракта reconciliation нет. Ревью: **confirmed**. Фикс: документированная обязанность reconciliation или lease/timestamp в строке.

### B8-D24 — BUG · low
- Локация: `lib.rs:792-842,938-970`. Expiry/действия из стора не сверяются с preparation (revoke не проверяет prepared==expected; undo не валидирует ClaimedUndo.action) — багги хост молча применяет иные длительности. Ревью: **confirmed**. Фикс: кросс-чеки → Error::Store.

### B8-D25 — BUG · low
- Локация: `lib.rs:95-135`. BatchTarget: конструкторы без валидации, pub-поля + Deserialize (`user_id<=0`, Username без имени, reply() с Some), «normalized» не нормализуется. Ревью: **confirmed** (+B8R-05 остаток по port payloads).

### B8-D26 — CODE_SMELL · low
- Локация: `lib.rs:20-35,619-931`. Таксономия: Store vs InvalidInput на идентичных мисвыравниваниях; нет source(); пустые батчи не short-circuit; смешанный actor_user_id не проверяется. Ревью: **confirmed**.

### B8-D27 — CODE_SMELL · info
- Локация: `lib.rs:5-7,538-548`. Мёртвая поверхность SenderChat (вне scope по доке модуля, все исполнители user-only); инварианты snapshot для undo не заявлены. Ревью: **confirmed**.

## B8 — teloxide-renderer (8)

> TG baseline (страница formatting, получена): HTML — `<`,`>`,`&` сущностями; `&quot;` поддержан. MarkdownV2 — в destination экранируются `)` и `\`; в code/pre только `` ` `` и `\`. Формат DateTime: `r|w?[dD]?[tT]?`. Ревью: 5 confirmed + 3 corrected.

### B8-D28 — SECURITY · high
- Локация: `html.rs:72-74,123-139`. Repro (проба батча и ревьюера): `link("https://e.com/\"><script>…","x")` → атрибут обрывается раньше времени; `escape()` обрабатывает только `&<>`, тогда как сиблинги (`code_block_with_lang` html.rs:100, render-IR render/html.rs:97-107) экранируют правильно.
- TG: **CONTRADICTS-TG** (HTML-style quoting; `&quot;` — поддержанная сущность).
- Фикс: экранировать `"` в `link` (общий write_attribute). Ревью: **confirmed пробой**.

### B8-D29 — SECURITY · medium
- Локация: `markdown.rs:84-96,101-103`. Repro (проба): label `x](https://evil.example/) [y` → подделка destination; HTML-твин экранирует, конвенция есть, но `link`/`user_mention` ей не следуют.
- TG: MarkdownV2 link syntax — **CONTRADICTS-TG**.
- Фикс: экранировать label (breaking) или пометить raw-markup API + тест. Ревью: **confirmed побайтно**.

### B8-D30 — BUG · medium
- Локация: `render/tag.rs:187`; `render.rs:110,147-148`. Repro (пробы): `TextMention(UserId(0))` паника в ilog10; overflow offset+length (debug panic / release wrap). Сущности приходят из десериализованных апдейтов — удалённо триггерируемые входы.
- Ревью: **corrected** — паника на новой базе исправлена, но `new`/`helper.rs` по-прежнему рендерят мусор, `try_new` опционален; остаток — garbage-render.

### B8-D31 — BUG · medium
- Локация: `render/tag.rs:58-66`; `render.rs:113,184-186`. Repro (пробы): zero-length Bold → `</b><b>`; сущность за концом текста → сфабрикованные хвостовые теги.
- Ревью: **corrected** (паника-сторона исправлена; мусорная эмиссия жива через new/helper).

### B8-D32 — SPEC_VIOLATION · medium
- Локация: `render.rs:154-182`; writer `render/markdown.rs:24`. Repro (проба): код `` a.b_c*d\e`f `` рендерится `` `a\.b\_c\*d\\e\`f` `` — избыточное экранирование портит round-trip кода; противоречит собственному escape_code контракту (`markdown.rs:187-195`).
- TG: **CONTRADICTS-TG** (внутри code/pre экранируются только `` ` `` и `\`).
- Фикс: контекст Code/Pre в IR-walk. Ревью: **confirmed побайтно**.

### B8-D33 — SPEC_VIOLATION · low
- Локация: `markdown/link_destination_policy.rs:2-4`; `render/markdown.rs:101-120`. Две политики destination расходятся; ни одна не экранирует space/newline/controls/`(`; newline в lang ломает fence в standalone-пути (IR-путь стрипит CR/LF). Ревью: **confirmed**. Фикс: единая политика.

### B8-D34 — SECURITY · medium
- Локация: `render/markdown.rs:79-94`. Repro (пробы): CustomEmoji id дословно — id `1) https://evil.example/ (` закрывает destination рано; `&unix=9` в DateTime format подделывает параметр. HTML-путь экранирует оба.
- TG: структура `tg://emoji?id=`, `tg://time?unix=&format=` — **CONTRADICTS-TG** (подделка параметров).
- Фикс: destination-эскейпинг id/форматов + валидация charset. Ревью: **confirmed**.

### B8-D35 — PERFORMANCE · low
- Локация: `render.rs:93-108`; `render/tag.rs:154-201`. Пересканирование на blockquote, String на DateTime-тег, clone на тег, expect на overflow. Ревью: **corrected** — rescan и String-аллокация исправлены ребазой; остальное живо.

## B8 — teloxide-statistics (8)

### B8-D36 — SPEC_VIOLATION · medium
- Локация: `reputation.rs:3-6,16-43,124-148`. Repro: loader принимает любые непустые имена фич, дубли, любую версию; FEATURES_V1/V2 whitelist никогда не консультируется вопреки доке («unknown feature names are rejected at load time»). Ошибочный порядок → тихие неверные скоры. Ревью: **confirmed**.
- Фикс: валидация по V1/V2 или исправить доку и запинить слабый контракт.

### B8-D37 — BUG · low
- Локация: `reputation.rs:47-65,152-158`. Pub-поля → инъекция NaN после загрузки; score проверяет только входы → overflow dot-product насыщает sigmoid в ложные 0.0/1.0/NaN. Ревью: **confirmed**. Фикс: приватные поля + валидированные конструкторы.

### B8-D38 — SPEC_VIOLATION · low
- Локация: `engagement.rs:10-50`. Ratios >1.0 при numerator>denominator; невозможные тройки принимаются (messages>0 при active_days=0). Ревью: **confirmed**. Фикс: документирование caller-trusted или None при нарушении.

### B8-D39 — PERFORMANCE · low
- Локация: `engagement.rs:55-86,139-177`. retention_table: Vec на когорту без лимита (огромный max_offset → hang/OOM); cumulative_returns пересканирует users×days на каждый горизонт. Ревью: **confirmed**. Фикс: bound + один sweep.

### B8-D40 — BUG · low
- Локация: `sentiment.rs:39-51`; `storage.rs:433-434,570`. Overflow паники (debug) / wrap (release) на экстремальных счётчиках (per-day saturate на u64::MAX, затем сумма по окну `+=`). Нужны коррумпированные/враждебные сохранённые данные. Ревью: **confirmed**. Фикс: saturating_add.

### B8-D41 — BUG · low
- Локация: `sentiment.rs:54-144`. Точное строковое сопоставление после стрипа только U+FE0F: skin-tone/ZWJ/пробелы → Unknown (тихо искажает агрегаты); skeleton String + линейный скан ~73 записей на вызов. Ревью: **confirmed**. Фикс: стрип модификаторов/trim, static map.

### B8-D42 — PERFORMANCE · medium
- Локация: `storage.rs:35-39,322-333,368-575`. Hotspots (частично документированы в коде): authors-index один CAS Vec — O(N²) общий, одна точка контеншна; applied-sets перекодируют всю историю на ingest; cumulative_returns — последовательный get на автора; окно реакций — get на день по неограниченному окну. Ревью: **confirmed**. Фикс: шардированные ключи индекса/prefix scan; ограниченные окна в крейте.

### B8-D43 — DOC · low
- Локация: `storage.rs:61-71,341-451,871`; `format.rs:10-30`; `tools/train_reputation.py:5`. Пустые id → InvalidKey завёрнут в StatsError::Storage (caller-ошибка смешана с backend, запинено тестом); диапазоны DayBoundary без валидации; truncation по char режет grapheme; message_link без guard на отрицательные id; Python-строка «nine FEATURES_V2» при списке из 12. Ревью: **confirmed**.

## B8R — пропущенное B8, найдено ревью (6)

### B8R-01 — BUG · medium
- Дубли registration-имён макросов при разных префиксах (проба `[foo, foo]`); остаток неймспейс-проверки D14. Фикс: та же финальная карта имён. Ревью: найден ревьюером (проба).

### B8R-02 — BUG · low
- Невалидируемый `prefix` с `@` → недостижимая команда (остаток D15). Фикс: отклонять `@` в prefix на этапе макроса. Ревью: найден ревьюером.

### B8R-03 — BUG · medium
- `try_new` не проверяет TG-правила вложенности: crossing-сущности, bold>code, nested blockquote — все пробы Ok. TG formatting задаёт ограничения вложенности. Фикс: валидация вложенности в try_new (и дефолт в new). Ревью: найден ревьюером (пробы).

### B8R-04 — SPEC_VIOLATION · low
- Формат DateTime не валидируется по TG regex `r|w?[dD]?[tT]?`. Фикс: валидация при конструировании. Ревью: найден ревьюером.

### B8R-05 — BUG · low
- Port-payload структуры moderation сверх BatchTarget без валидации (остаточный класс B8-D25). Фикс: валидирующие конструкторы. Ревью: найден ревьюером.

### B8R-06 — ARCHITECTURE · low
- Несогласованные лимиты CAS-retry в auth (4/4/4/16/16) → 500 при контеншне. Фикс: единая документированная retry-политика. Ревью: найден ревьюером.

## B3 — транспорт / outbound (17) — backfill досье

> Ревью завершено (B3-review.md): D01/D02/D05/D07 **confirmed** (D01 — с эмпирикой), D03 confirmed с поправками, **D06 скорректирован в low** (контракт #404). База `00e24f93`, перепроверено на `60ef6e74` где отмечено.

### B3-D01 — BUG · high
- Локация: `scheduler.rs:1366-1408` (promote), `:1442-1471` (rearm), `:2350-2359` (next_deadline), `actor.rs:1250-1270` (сон 365 дней), константа `scheduler.rs:41`.
- Repro (проба ревьюера): припаркованные задачи зависают бессрочно — promote одна голова за тик, re-armed `until == now` игнорируется `next_deadline`, актор спит ~365 дней. Пути спасения требуют внешних событий (snapshot/set_limits/cancel) — автономного нет.
- Контракт: liveness шедулера. origin/next: механизм присутствует (перепроверено).
- Фикс: promote в цикле до future-deadline; immediate wakeup для `until <= now`. Ревью: **confirmed**.

### B3-D02 — BUG · medium
- Локация: `scheduler.rs:1618-1627`; тест `bounded_model_reservation_succession_inverts_fifo` (`:5391-5430`, перегнан ревьюером PASS).
- Repro: succession даёт порядок грантов `[0,1,3,2]` — FIFO внутри effective priority нарушен (контракт `scheduler.rs:7-13`).
- Фикс: reinsert по исходной позиции (enqueue sequence). Ревью: **confirmed**.

### B3-D03 — BUG · medium
- Локация: actor panic handling + Instant-арифметика. Паника актора глотается (тихая смерть шедулинга); экстремальные длительности приближаются к overflow. Поправки ревьюера: серверный RetryAfter ограничен `Seconds(u32)` (~136 лет → freeze, см. B3R-01); panic-hook печатает в stderr; lane debug_assert недостижим через публичный API.
- Фикс: типизированная ошибка смерти актора + кламп длительностей. Ревью: **confirmed с поправками**.

### B3-D04 — BUG · medium
- Локация: `net/request.rs` чтение тела. Ответы материализуются без лимита размера. TG обещаний по размеру ответов нет (limit — счётный 1–100); локальная ресурсная политика. Фикс: cap байтов с типизированной ошибкой. Ревью: confirmed (батч).

### B3-D05 — BUG · medium
- Локация: `net/request.rs:20,135-140`. Repro: любой 5xx спит 10 c *до* чтения тела; статус/`error_code` отбрасываются. Ревью добавляет: native-путь тоже ест бюджет 17 c.
- TG: конверт ошибок — `error_code` «subject to change», `parameters` «can help automatically handle» (получено). Вердикт TG-SILENT (политика); кандидат стоит как robustness.
- Фикс: тело сначала (bounded), классификация по error_code/retry_after. Ревью: **confirmed**.

### B3-D06 — CODE_SMELL · low (скорректировано с medium)
- Локация: `net.rs:83-88`; plumbing `timeout_hint`. Ревью: факты верны, но это **задокументированный запинненный тестами контракт #404** (`payload.rs:33-40`, `timeout_hint_contract.rs`) — мёртвая сантехника, не Medium-дефект. Фикс — решение мейнтейнера (удалить/документировать hint-путь).

### B3-D07 — BUG · medium
- Локация: `adaptor.rs:81-103` vs `errors.rs:170-192`. `OutboundRequestError` теряет source chain и классификацию `is_api_error()` (guard определённого ответа сервера) — downstream retry-логика теряет сигнал неоднозначности; in-repo коллеров не затронуто. Фикс: сохранить source+классификацию. Ревью: **confirmed**.

### B3-D08 — ARCHITECTURE · low
- Backpressure слабее заявленного: unbounded lifecycle channel + до 2× capacity pending. Фикс: единые границы, документированный worst case. Ревью: confirmed (батч).

### B3-D09 — PERFORMANCE · low
- `InMemoryOutboxStore` хранит все записи навсегда, сканирует/сортирует все на каждый claim. Фикс: eviction/claim-index (открытый PR #728 рядом). Ревью: confirmed (батч).

### B3-D10 — BUG · low
- Reschedule outbox при недоступности шедулера без бюджета попыток → бесконечная передоставка. Фикс: бюджет попыток + dead-letter. Ревью: confirmed (батч).

### B3-D11 — SECURITY · low
- Пробелы редакции токена вне `From<reqwest::Error>` пути. Фикс: единая точка редакции. Ревью: confirmed (батч).

### B3-D12 — BUG · low
- Потеря source() на границе outbox worker. Фикс: нести цепочку. Ревью: confirmed (батч).

### B3-D13 — BUG · low
- Локальные downloads несогласованы (`bot/download.rs:28-92` vs `net/download.rs:106-165`); сетевой путь не делает flush. TG документирует local file-path (получено) — интенция согласована, реализация разошлась (+containment B3R-02). Фикс: унификация + flush-политика. Ревью: confirmed (батч).

### B3-D14 — PERFORMANCE · low
- Hot-path clone/аллокации в adaptor/scheduler/envelope (частично закрыто merged #721 boxing AcquireInner). Фикс: measure-first по горячим путям. Ревью: confirmed (батч), остаток не оценён.

### B3-D15 — ARCHITECTURE · low
- Предположения workers-target нигде не enforced типами (Emscripten fetch выбирается cfg в net-слое). Фикс: type-level или документирование. Ревью: confirmed (батч).

### B3-D16 — BUG · low
- `Bot::new`/`from_env` (`bot.rs:71-157`) паникуют на env/TLS/proxy; fallible-альтернативы нет. Фикс: `try_new` (additive). Ревью: confirmed (батч).

### B3-D17 — ARCHITECTURE · low
- Штрафы RetryAfter всегда следуют scope запроса (задокументированная временная политика). TG: retry_after — только секунды, без scope (получено ResponseParameters). Фикс: решение мейнтейнера по семантике scope + кламп (ср. B3R-01). Ревью: confirmed (батч).

## B6 — listeners / utils / drafter (13) — backfill досье

> Ревью завершено (B6-review.md, на `60ef6e74`): D05 **опровергнут** (полностью исправлен #766); D01 confirmed-наследован; D08 confirmed+расширен; D04/D10/D11/D12 corrected; **новый high B6R-01** опровергает «No High» у B6.

### B6-D01 — SECURITY · medium
- Локация: `axum.rs:325-328` (идентично на `60ef6e74` и upstream master:174 — **унаследован**).
- Repro: `axum_no_setup` без `secret_token` принимает любые POST (`None == None` проходит); пример в доке сам с `None`.
- TG: `setWebhook` — секрет опционален, header только «if specified» (получено). Поведение согласовано с TG при незаданном секрете; дефект — молчаливо небезопасный дефолт teloxide.
- Фикс: требовать секрет для internet-facing хелпера (или громкий warning + переименование), constant-time сравнение (с D02). Ревью: **confirmed (унаследован)**.

### B6-D02 — SECURITY · low
- Локация: сравнение секрета в axum.rs (FIXME в исходниках, присутствует на новой базе). Timing side-channel. Фикс: constant-time (subtle уже в графе). Ревью: **confirmed**.

### B6-D03 — BUG · low
- Лимит тела webhook — только неявный дефолт axum (2 MiB), не документирован и не тестирован. Фикс: явный `DefaultBodyLimit` + документированный лимит + тест на oversized. Ревью: **confirmed**.

### B6-D04 — BUG · low
- Detached spawned server с `expect` при serve-ошибке. Ревью: **corrected** — механизм да, impact нет: диспетчер завершается с Ok молча, а не висит; остаток — потеря delete-on-stop на serve-error пути.

### B6-D05 — FALSE_POSITIVE (исправлено) · low
- Ревью: **опровергнут** — merged #766 закрыл полностью: `validate`/`try_build` (polling.rs:180-214), билдер `#[non_exhaustive]`, тест на все 256 значений limit проходит. Исключён.

### B6-D06 — SPEC_VIOLATION · low
- Публичные поля `webhooks::Options` обходят валидацию секрета/диапазона/пути (тот же класс, что закрытый D05). Фикс: валидированное конструирование по образцу polling. Ревью: **confirmed**.

### B6-D07 — BUG · low
- `hint_allowed_updates`: polling молча перезаписывает, webhooks игнорируют полностью. TG документирует allowed_updates для обоих методов; расхождение hint-API — внутреннее дело teloxide. Фикс: единая семантика или документированное расхождение. Ревью: **confirmed**.

### B6-D08 — BUG · low
- Локация: `utils/shutdown_token.rs:138-163` (текст паники на :140 и на новой базе); корень общий с B5-D04.
- Repro: отмена dispatch-future → токен не-Idle → повторный dispatch паникует; ревьюер расширяет: `shutdown()`-futures могут клинить навсегда. Фикс: reset-on-drop (общая единица с B5-D04). Ревью: **confirmed+расширен**.

### B6-D09 — CODE_SMELL · low
- Дублирование commit/finish в терминальной машине drafter (~375 строк каждая + 3 cleanup-варианта). Фикс: одна параметризованная терминальная рутина. Ревью: **confirmed**.

### B6-D10 — BUG · low
- Mutex-poison каскад при панике в пользовательских колбэках drafter; контракты паники не задокументированы. Ревью: **corrected** (ядро стоит, отдельные фасеты пофикшены после B6).

### B6-D11 — PERFORMANCE · low
- Snapshot превью берётся (и клонируется) дважды за попытку; пользовательский `snapshot()` может выполняться дважды с разными результатами. Ревью: **corrected** (ядро стоит, фасеты частично исправлены).

### B6-D12 — ARCHITECTURE · low
- `InProcessRateLimiter`: unbounded waiters, O(n) пересканирования, yield-spin, тихий permit fallback. Ревью: **corrected** (ядро стоит, фасеты частично исправлены).

### B6-D13 — CODE_SMELL · info
- Дубли хелперов (`has_uri_scheme`, `escape_html`, три `Parsed*`); мёртвая поверхность фичи `webhooks` без axum. Ревью: **confirmed**.

## B6R — пропущенное B6, найдено ревью (6)

### B6R-01 — BUG · high
- Локация: `polling.rs:564-567` → fallthrough `:611-648`.
- Repro (временный тест ревьюера, создан/прогнан/удалён): следующий запрос создаётся в том же `poll_next`, что принял обычный батч, с offset, замороженным до выдачи буфера → запрос №2 с `offset=0`, потребитель получает `[10, 11, 10]` — каждый дренированный батч доставляется дважды, watermark идёт назад. Все 16 существующих polling-тестов проходят (stop/drop до опроса префетча маскируют баг).
- Контракт: семантика offset getUpdates (TG: «recalculate offset after each server response», offset = высший полученный id + 1 — получено).
- Фикс: пересчитывать offset в момент префетча из выданного watermark; регрессионный тест на скриптованном HTTP-транспорте (≥3 poll). Ревью: **найден ревьюером, воспроизведён пробой**.

### B6R-02 — BUG · medium
- One-shot webhook listener: повторный dispatch молча Ok без обработки (listener потреблён). Фикс: ошибка или документированная переиспользуемость. Ревью: найден ревьюером.

### B6R-03 — BUG · medium
- Проглоченный фейл `delete_webhook` в `polling_default` → вечный конфликт-луп с TG (webhook ещё установлен на сервере). Фикс: surfacing/retry с backoff + лог. Ревью: найден ревьюером.

### B6R-04 — BUG · low
- Паника `backoff_strategy` в `poll_next` без контракта (паника сквозь poll стрима). Фикс: документирование или containment. Ревью: найден ревьюером.

### B6R-05 — BUG · low
- Poison-unwrap в `ClosableSender`. Фикс: poison recovery. Ревью: найден ревьюером.

### B6R-06 — CODE_SMELL · low
- `ParseError` (rich-text time utils) без `#[non_exhaustive]` — добавление вариантов ломает downstream exhaustive matches. Фикс: аннотация (breaking один раз). Ревью: найден ревьюером.

## B1 — core types (23) — backfill досье

> Ревью завершено (B1-review.md, на `60ef6e74`): 18 confirmed, 5 corrected, 0 refuted. Счётчики ревьюера своим grep: 35 tag-атрибутов/29 файлов, `serde(other)` ×1, deny_unknown ×1, schemars 653/220, unsafe 0; тесты ревьюера 426 passed.

### B1-D01 — BUG · high (счёт скорректирован)
- Локация: tagged enum по `types/**` (напр. `reaction_type.rs:8-35`, `message_origin.rs:10-47`); единственный fallback `message_entity.rs:380`; catch-all `update.rs:734-741`.
- Repro: новый TG-дискриминатор → декодирование всего объекта падает; на уровне Update деградирует в `Error(Value)` с потерей типизированного доступа.
- Пересчёт ревьюера: 35 атрибутов в 29 файлах ≠ 35 enum; 4 сайта уже защищены (MessageEntityKind, KeyboardButtonPollType manual Any, KnownRichTextObject/RichBlockKind manual wrappers), 1 macro-шаблон, 2 атрибута = 1 enum. Итог: **~29 enum без fallback, ~21 incoming-reachable** — high устоял.
- TG: типы эволюционируют по changelog; обещания толерантности к unknown-tag в доке нет (TG-SILENT) — нарушена собственная forward-compat политика teloxide (прецеденты: RichBlock::Unknown(Value)).
- Фикс: payload-preserving Unknown-варианты эволюционирующим семьям или документированный hard-fail контракт по типам. Ревью: **скорректирован счёт, суть confirmed**.

### B1-D02 — BUG · medium
- Локация: `unique_json_value.rs:8-14,112-119`; enforced `message.rs:296,1385`; plain-Value `rich_message.rs:97,212,543`.
- Repro: дубли ключей в RichText/RichBlock схлопываются last-wins внутри Map до dispatch (молча сливаются поля обоих вхождений); legacy-поля InputMessageContent перезаписываются. Ревью: **confirmed** (рядом открытый PR #741).

### B1-D03 — BUG · medium
- Локация: `update.rs:371` (единственный deny_unknown_fields); `message.rs:837-846`. Unknown-поля молча теряются при round-trip; preservation частичная (только top-level MessageApiKwargs). Ревью: **confirmed**.

### B1-D04 — SPEC_VIOLATION · medium
- Локация: `percentage.rs:33-52`/`rgb.rs:76-84` строго vs `dice.rs:15-17`/`background_fill.rs:41-55`/`birthdate.rs:9-12` только док.
- Repro: Percentage 101 валит объект целиком; Dice 65 принимается; rotation 360–65535 принимается; Birthdate 0 принимается. Ревью: **confirmed**.

### B1-D05 — SECURITY · medium (скорректирован)
- Локация: `user.rs:69-71`, `bot_full_info.rs:69-101`, `message.rs:3398-3440`, `story.rs:29-32`.
- Ревью: `parse().unwrap()` на 4 сайтах практически недостижим как краш (WHATWG кодирует, не отклоняет) — дефект **семантический (injection через `&`/`?`/`#`/`/` в username)**, плюс реальная недокументированная паника в `BotFullInfo::username()` (expect на None). На новой базе присутствует (`user.rs:70`).

### B1-D06 — FALSE_POSITIVE (исправлено) · medium
- Ревью: **исправлен между базами** — `default` на date убран (`message_origin.rs:14,22,30,41`), тесты добавлены. Исключён.

### B1-D07 — BUG · medium
- Локация: `input_message_content.rs:28-36,101-153`. Payload с `message_text` + location-полями декодируется как Text, location молча игнорируется (exclusivity enforced только на rich-пути). Ревью: **confirmed**.

### B1-D08 — ARCHITECTURE · medium
- Локация: `unique_json_value.rs:117,225-234`. Ручные диспетчеры JSON-центричны (hardcode human_readable); реконструкция чисел — приватный маркер `$serde_json::private::Number` serde_json: смена внутренностей serde_json молча меняет декодирование. Ревью: **confirmed**.

### B1-D09 — BUG · medium
- Локация: `input_file.rs:193-199,569-594`. Тот же корень, что B4-D02 (одна единица фикса): shared-reader буферизует весь ридер без лимита. Ревью: **confirmed с оговоркой** (ридер поставляет приложение — DoS-фрейминг завышен; риск — непреднамеренное удержание).

### B1-D10 — BUG · medium
- Локация: `input_file.rs:46-50,208-221`. Attach-id нестабилен между pre-init клонами (per-value OnceCell); override имени не сбрасывает id; Eq игнорирует id. Ср. B4-D03. Ревью: **confirmed**.

### B1-D11 — BUG · medium
- Локация: `message_entity.rs:338-381`. Unknown-сущность не хранит tag/payload; round-trip переписывает type в `"unknown"`, теряя поля (тест проверяет только decode). Ревью: **confirmed**.

### B1-D12 — PERFORMANCE · low
- Буферизация всего payload на каждом уровне dispatch; Utf16OffsetMap пересобирается на каждый вызов. Ревью: **confirmed**.

### B1-D13 — PERFORMANCE · low
- `large_enum_variant` подавлен file-wide в 3 крупнейших enum; boxing несогласованен. Ревью: allow×3 на месте на HEAD, size_of-ассёртов нет; вся открытая boxing-серия (#717–#725) **не предки `60ef6e74`**, не смержена.

### B1-D14 — CODE_SMELL · low
- `chat_id.rs:94-105`: мёртвый в production `to_bot_api` держится `#[allow(unused)]` ради тестов. Ревью: **confirmed**.

### B1-D15 — CODE_SMELL · low
- 3 policy-модуля не объявлены в дереве types.rs, тянутся через `#[path]`; re-export'ы оторваны от деклараций. Ревью: **confirmed**.

### B1-D16 — DOC · low
- 15 TODO/FIXME в types/** (включая sender_chat loss `message.rs:4401`, missing getters `:3352`, unchecked base64 `encrypted_credentials.rs:24`); stale-комментарий про schema.ron в `dice.rs:34-36`. Ревью: **confirmed**.

### B1-D17 — DOC · low
- Опечатка «timestump» (`types.rs:487`), тест пинит её (`until_date.rs:99`). На новой базе присутствует (перепроверено). Ревью: **confirmed**.

### B1-D18 — ARCHITECTURE · low (скорректировано)
- JsonSchema только под cfg(test) (653/220 — счёт ревьюера совпал). Ревью: **corrected** — `False` лишён и derive, и `schemars(with)` (B1 занизил); но жив crate-wide в `net/` — не dead code. Нужно решение: schemars как публичная фича или тест-only с документированием.

### B1-D19 — ARCHITECTURE · low
- Ни одного `#[non_exhaustive]` на 464 структурах/82 enum — каждый новый вариант/поле TG ломает downstream exhaustive matches; compat-решение не зафиксировано. Ревью: **confirmed**.

### B1-D20 — PERFORMANCE · low (скорректирован)
- Hot-path клоны: `keyboard_button.rs:232-238`, `transaction_partner.rs:139-166`, `paid_media.rs:97-100`. Ревью: **corrected** — `*_ref` геттеры добавлены ребазой для transaction_partner (`:140-172`, merged #742); ButtonRequest/PaidMedia клоны остались.

### B1-D21 — SECURITY · low
- Derived Debug у `UpdateKind::Error(Value)` (`update.rs:96-97,233`) печатает полный payload (может включать credential-поля) против намеренно редактированного Debug у остальных opaque carriers. Ревью: **confirmed**.

### B1-D22 — BUG · low
- `ChatId::to_bare` (`chat_id.rs:66-79,109-114`) угадывает тип пира для out-of-range id (i64::MIN → Channel; 0 → User(0)); тесты пинят угадайку. Ревью: **confirmed**.

### B1-D23 — CODE_SMELL · low
- Таблица rich-text на 28 вариантов в 4 параллельных ручных списках (`rich_message.rs:174-408`) — риск drift; файл уже демонстрирует macro-table паттерн (`rich_text_wrapper!`). Ревью: **confirmed**.

## B1R — пропущенное B1, найдено ревью (4 живых + 1 исправленная группа)

### B1R-01 — BUG · low
- Panic inventory неполон: пропущены expect'ы `input_file.rs:600-601` и недокументированный assert в `max_quantity`. Фикс: документировать/contain.

### B1R-02 — BUG · low
- Вторая фабрикация default: `FileMeta.size = u32::MAX` (`file.rs:91-97`) — правдоподобные ложные метаданные (как epoch у B1-D06). Фикс: честный Option/ошибка.

### B1R-03 — FALSE_POSITIVE (исправлено) · low
- Explicit-null эмиттеры, `TopicId(i32)`, Vec-аллокации `files()` — на старой базе, **исправлены ребазой** по ревьюеру. Исключено.

### B1R-04 — DOC · low
- Две пропущенные опечатки: «choro» (`types.rs:482`), self-ref (`sticker.rs:98`). Исправить opportunistic.

## B9 — formal / CI / тесты (13) — backfill досье

> Ревью завершено (B9-review.md): 11 confirmed, 2 corrected (D04: подтеза про floating stable в async опровергнута — там pinned nightly-2025-06-12, но B9 пропустил floating stable/beta в ci.yml:154,157; D05 severity → low), 0 refuted, +8 пропущенных (B9R-01…08 — досье выше). Все кандидаты B9 — класс процесса/CI, если не указано иное; TG: нет.

### B9-D01 — ARCHITECTURE · high
- Локация: `utf16-verification.yml:141-150`; `check_utf16_obligations.py:45-55,103-104` (evidence ревьюера).
- Repro: новая семантика в production без Lean-обязательства → формальный гейт зелён (сверяет манифесты сами с собой; diff против базы и проверки полноты нет).
- Нарушенный контракт: правило AGENTS.md «Lean evidence на каждое agent-изменение production» не enforced механически; гейт ловит drift моделированного, не отсутствие модели.
- Фикс: proof-impact декларация в CI (изменённые production-файлы vs 27 симлинкнутых: пересечение или записанная диспозиция). Ревью: **confirmed**.

### B9-D02 — ARCHITECTURE · medium
- Локация: `ci.yml:49-52` — `ci-pass` нужны только fmt+test+check-examples; formal/deep/async — отдельные чеки.
- Repro: падение формального гейта не роняет агрегатный сигнал «CI succeeded» (зависимость от branch protection извне репо не видна).
- Фикс: включить formal job в aggregate needs или документировать required-check set в репо. Ревью: **confirmed**.

### B9-D03 — BUG · medium
- Локация: path-фильтры entity-tdlib-oracle.yml (пропускает `teloxide-renderer/**`, который сам дифференциально тестирует), experimental-cloudflare-tokio.yml:5-6 (только PR→next, ручной список), statistics-ci.yml (пропускает teloxide-storage), mutation-gamma.yml (PR только при изменении своего workflow).
- Repro: renderer-only изменение → tdlib oracle job молча пропущен. Фикс: расширить списки до компилируемых крейтов или убрать фильтры для PR. Ревью: **confirmed**.

### B9-D04 — ARCHITECTURE · medium (скорректировано)
- Локация: deep-testing.yml установки без `--version`, floating nightly, untagged образы, четыре разных nightly.
- Ревью: **corrected** — async-нога запинена (nightly-2025-06-12); B9 пропустил floating stable/beta в `ci.yml:154,157`. Ядро претензии стоит.

### B9-D05 — ARCHITECTURE · low (скорректировано с medium)
- Все раннеры ubuntu-*; wasm/emscripten/workerd — только experimental job (PR→next, path-filtered, beta toolchain).
- Ревью: факты точны, severity → low (обещания поддержки Windows/macOS/wasip в репо нет; Workers прямо дисклеймнут в README). Ревью: **corrected**.

### B9-D06 — ARCHITECTURE · medium
- Локация: deep-testing.yml:88,127,160 (mutants пропускают PR в `next` — дефолтный интеграционный таргет), :209-232 (fuzz бюджеты 20–60 c; weekly повторяет те же бюджеты), coverage без порога.
- Фикс: mutant job хотя бы для offset-хелперов на PR в next; отдельный long-budget scheduled fuzz. Ревью: **confirmed**.

### B9-D07 — CODE_SMELL · low
- Локация: `ci.yml:202-205` — шаг «Downgrade deps for MSRV» дословно `exit 0` (верифицировано дословно координатором и ревьюером) при комментарии, обещающем даунгрейды, которых нет.
- Фикс: реализовать или удалить шаг + исправить комментарий. Ревью: **confirmed дословно**.

### B9-D08 — ARCHITECTURE · medium
- Локация: `AxiomAudit.lean:31-45` (ручной список модулей); `check_utf16_formal_gate.sh` мутирует только 5 из 27 хелперов.
- Repro: новый Spec/Proofs модуль вне хардкод-списка ускользает от untagged-theorem скана; 22 хелпера без semantic-drift сценариев.
- Фикс: выводить множество аудита из файлов на диске; расширить drift-сценарии минимум на хелпер от каждого крейта. Ревью: **confirmed**.

### B9-D09 — DOC · low
- Локация: `docs/testing.md:171` («six reviewed refinements»), `:286-291` (58 теорем / «all six») при фактах 45 обязательств (60ef6e74) / 134+ теорем; строка :171 проверена координатором.
- Фикс: регенерация чисел из манифестов + CI grep-check. Ревью: **confirmed**.

### B9-D10 — DOC · low
- Локация: `Justfile:23` («Run all checks we do in CI» — фактически только fmt+clippy/test/docs, без formal gate и --locked); скрипты без CI-вызывающего (`benchmark_utf16_lookup.rs` — 0 ссылок, modular-baseline.py и др.).
- Фикс: исправить комментарий или добавить ноги; пометить manual-only скрипты. Ревью: **confirmed**.

### B9-D11 — BUG · low
- Локация: `crates/teloxide/tests/postgres.rs:25-31` и сервисные тесты (`#[cfg_attr(not(CI_POSTGRES), ignore)]`): локальный `cargo test` сообщает успех, молча пропуская их; фикс. имена БД/порты 7777–7779.
- Фикс: видимый notice при выкомпиляции; эфемерные БД/порты в CI. Ревью: **confirmed**.

### B9-D12 — ARCHITECTURE · low
- Локация: `utf16-verification.yml:66,83` — guidance-only PR (M-mode правки AGENTS.md при верифицированном merge-commit) пропускают формальный гейт целиком и зелёны.
- Слабость: AGENTS.md *есть* вход proof-политики — его ослабление смержится с зелёным «formal» чеком (механизм скипа сам по себе хорошо защищён: аномалия ⇒ полный прогон).
- Фикс: дешёвые manifest/source-link проверки даже на skip-пути или нейминг чека под скип. Ревью: **confirmed**.

### B9-D13 — DOC · low
- Локация: тривиальные constant-equality обязательства (pre_close 3 байта, custom_emoji_open 2 байта, empty_json_object) — каждое ~15 строк с `rfl`; 13/27 доменов на inline-spec в lib.rs вместо независимых Spec-файлов.
- Нарушение (честность отчётности): «41 proved» (теперь 45) читается как 41 содержательное доказательство.
- Фикс: помечать constant-only обязательства в манифесте/доках. Ревью: **confirmed**.

## Ожидается (ещё не кандидаты)

Батчи B1 (types — самый TG-насыщенный), B2, B4, B5, B7, B8 ещё работают;
независимые ревью B3 и B9 ещё идут. Их кандидаты будут добавлены сюда с
TG-вердиктами и PR-сверкой до любого предложения исправлений.
