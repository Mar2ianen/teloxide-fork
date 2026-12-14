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

## Ожидается (ещё не кандидаты)

Батчи B1 (types — самый TG-насыщенный), B2, B4, B5, B7, B8 ещё работают;
независимые ревью B3 и B9 ещё идут. Их кандидаты будут добавлены сюда с
TG-вердиктами и PR-сверкой до любого предложения исправлений.
