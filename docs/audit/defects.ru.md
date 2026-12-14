# Реестр дефектов

Жизненный цикл статуса: `open` → `triaged` → `fixed` (с репродуктором +
тестами + Lean-evidence по корневому AGENTS.md) | `registered`
(задокументирован, отложен с обоснованием) | `wontfix` (обоснованный отказ).
Severity присваивает обнаруживший батч и подтверждает координатор. Дефект не
фиксируется без evidence `file:line`. Агрегация из отчётов батчей B1–B9 в
процессе.

| ID | Severity | Батч | Evidence | Суть | Статус |
|---|---|---|---|---|---|
| B9-D01 | high | B9 | utf16-verification.yml; батч B9 | Формальный гейт доказывает лишь существующие 41 обязательство; новая немоделированная семантика проходит зелёной | open |
| B9-D02 | medium | B9 | .github/workflows/ci.yml:49-52 | Агрегат `ci-pass` исключает formal/deep/async; зависимость от branch protection неизвестна | open |
| B9-D03 | medium | B9 | entity-tdlib-oracle.yml, experimental-cloudflare-tokio.yml:5-6, statistics-ci.yml | Path-фильтры молча пропускают релевантные джобы (renderer/storage) | open |
| B9-D04 | medium | B9 | deep-testing.yml:37-38,71,109,146,181,207 | Плавающие версии тулчейнов/образов подрывают воспроизводимость | open |
| B9-D05 | medium | B9 | все workflows (`runs-on: ubuntu-*`) | Тестируется только Linux; wasm/emscripten/workerd — на одном experimental job | open |
| B9-D06 | medium | B9 | deep-testing.yml:88,127,160,209-232 | Глубина mutation/fuzz на `next` advisory; бюджеты fuzz 20–60 c | open |
| B9-D07 | low | B9 | .github/workflows/ci.yml:202-205 | MSRV downgrade step — no-op (`exit 0`) при комментарии об обещанных downgrade | open |
| B9-D08 | medium | B9 | AxiomAudit.lean:31-45; check_utf16_formal_gate.sh | Хардкод списка аудируемых модулей; semantic-drift покрывает 5 из 27 хелперов | open |
| B9-D09 | low | B9 | docs/testing.md:171,286-291 | Устаревшие счётчики верификации («six refinements», 58 vs факт 41/134) | open |
| B9-D10 | low | B9 | Justfile:23; scripts/ | `just ci` преувеличивает покрытие; ряд скриптов без CI-вызывающего | open |
| B9-D11 | low | B9 | crates/teloxide/tests/postgres.rs:25-31 | Сервисные тесты локально молча ignored; фикс. порты/БД | open |
| B9-D12 | low | B9 | utf16-verification.yml:66,83 | Guidance-only PR пропускают формальный гейт полностью | open |
| B9-D13 | low | B9 | Proofs/MarkdownPreFence.lean и др. | Тривиальные constant-equality «доказательства» раздувают счётчик «41 proved» | open |
| DOC-01 | low | coord | crates/teloxide-core/src/lib.rs:80 | `missing_docs` deny закомментирован в teloxide-core | open |
| B6-D01 | medium | B6 | crates/teloxide/src/update_listeners/webhooks/axum.rs:325-328 | `axum_no_setup` без `secret_token` принимает любые POST (оба `None` → pass); пример в доке сам с `None` | open |
| B6-D02 | low | B6 | axum.rs (FIXME в исходниках) | Сравнение секрета не constant-time | open |
| B6-D03 | low | B6 | axum webhook path | Лимит тела — только неявный дефолт axum (2 MiB), не документирован/не тестирован | open |
| B6-D04 | low | B6 | axum() setup | Detached spawned server паникует при ошибке serve; delete-on-stop может теряться | open |
| B6-D05 | low | B6 | PollingBuilder::limit | Валидация обходится через публичные поля — **ОПРОВЕРГНУТ ревью B6: полностью исправлен merged #766** (`validate`/`try_build` polling.rs:180-214, билдер `#[non_exhaustive]`, тест на все 256 значений limit проходит) | false_positive (fixed) |
| B6R-01 | **high** | B6-review | crates/teloxide/src/update_listeners/polling.rs:564-567,611-648 (воспроизведено пробой, тест удалён) | Следующий poll-запрос создаётся в том же вызове `poll_next`, что принял батч, с offset, замороженным до выдачи буфера → запрос №2 с offset=0, потребитель получает `[10,11,10]`; каждый дренированный батч доставляется дважды, watermark идёт назад. Все 16 существующих polling-тестов проходят (маскируют stop/drop до опроса префетча) | open |
| B6R-02 | medium | B6-review | жизненный цикл webhook listener | One-shot webhook listener: молчаливый Ok при re-dispatch | open |
| B6R-03 | medium | B6-review | путь delete_webhook в polling_default | Проглоченный фейл delete_webhook → вечный конфликт-луп | open |
| B6R-04 | low | B6-review | backoff_strategy в poll_next | Panic-путь без контракта | open |
| B6R-05 | low | B6-review | ClosableSender | Poison-unwrap путь | open |
| B6R-06 | low | B6-review | ParseError (rich-text utils/time) | Нет `#[non_exhaustive]` | open |
| DOC-02 | low | coord | rustdoc на 60ef6e74: lib docs teloxide + teloxide-storage | 6 битых intra-doc ссылок (`SqliteStorage`×3, `RedisStorage`, `webhooks`×2) — предсуществующие предупреждения, проверено `cargo doc --workspace --no-deps` 14.12.2026 | open |
| B6-D06 | low | B6 | webhooks::Options | Публичные поля обходят валидацию секрета/диапазона/пути | open |
| B6-D07 | low | B6 | polling vs webhooks | `hint_allowed_updates`: polling молча перезаписывает, webhooks игнорируют полностью | open |
| B6-D08 | low | B6 | crates/teloxide/src/utils/shutdown_token.rs:138-163 | Отмена dispatch-future оставляет токен не-Idle; повторный dispatch паникует | open |
| B6-D09 | low | B6 | drafter terminal machine | commit/finish логика почти продублирована (~375 строк каждая) | open |
| B6-D10 | low | B6 | drafter | Каскад mutex-poison при панике в пользовательских колбэках; контракты не задокументированы | open |
| B6-D11 | low | B6 | drafter preview | Snapshot берётся (и клонируется) дважды за попытку; пользовательский `snapshot()` может дать разные результаты | open |
| B6-D12 | low | B6 | InProcessRateLimiter | Неограниченные waiters, O(n) пересканирования, yield-spin, тихий fallback permit | open |
| B6-D13 | info | B6 | utils/time, sugar, webhooks feature | Дубли хелперов (`has_uri_scheme`, `escape_html`); мёртвая поверхность фичи `webhooks` без axum | open |
| B3-D01 | **high** | B3 | crates/teloxide-core/src/outbound/scheduler.rs:1362-1366,41; actor.rs:1269 | Припаркованные (reserved) задачи могут бессрочно зависать в пустой очереди: promote — одна голова за тик, re-armed `until == now` игнорируется `next_deadline`, актор спит ~365 дней | open |
| B3-D02 | medium | B3 | scheduler reservation succession (тест пинит `[0,1,3,2]`) | Нарушение FIFO внутри effective priority при succession резерваций | open |
| B3-D03 | medium | B3 | outbound actor | Паники актора молча глотаются; экстремальные длительности переполняют `Instant` | open |
| B3-D04 | medium | B3 | net/request.rs чтение ответа | HTTP-ответы материализуются в память без лимита | open |
| B3-D05 | medium | B3 | net/request.rs:20,135-140 | Любой 5xx спит 10 c перед чтением тела; HTTP-статус/`error_code` в остальном отбрасываются | open |
| B3-D06 | low (скорректировано ревью B3 с medium: задокументированный, запинненный тестами контракт #404 в payload.rs:33-40 — мёртвая сантехника, не Medium-дефект) | B3 | net.rs:83-88; timeout_hint | Общий дефолтный таймаут 17 c управляет download/upload/long-poll; `timeout_hint` прокинут и отброшен | open |
| B3R-01 | medium | B3-review | обработка RetryAfter в outbound (Seconds(u32), ~136 лет) | Неклампнутый серверный RetryAfter морозит scope на ~136 лет | open |
| B3R-02 | medium | B3-review | crates/teloxide-core/src/bot/download.rs:63-78 | Loopback download копирует любой абсолютный путь от сервера без containment | open |
| B3R-03 | medium | B3-review | crates/teloxide-core/src/outbound/outbox.rs:389 | Непроверенный `Instant + renew_period` в heartbeat outbox | open |
| B3-D07 | medium | B3 | OutboundRequestError (errors.rs) | Теряются цепочка source() и классификация `is_api_error` | open |
| B3-D08 | low | B3 | outbound actor backpressure | Граница слабее заявленной: unbounded lifecycle channel, до 2× capacity pending | open |
| B3-D09 | low | B3 | InMemoryOutboxStore | Хранит все записи навсегда; сканирует/сортирует все записи на каждый claim | open |
| B3-D10 | low | B3 | outbox worker | Reschedule при недоступности шедулера без бюджета попыток (бесконечный цикл) | open |
| B3-D11 | low | B3 | пути редакции токена | Пробелы редакции вне пути `From<reqwest::Error>` | open |
| B3-D12 | low | B3 | граница outbox worker | Потеря source() на границе | open |
| B3-D13 | low | B3 | bot/download.rs vs net/download.rs | Локальный download несогласован между путями; сетевой путь не делает flush назначения | open |
| B3-D14 | low | B3 | adaptor/scheduler/envelope | Clone и аллокации на hot-path | open |
| B3-D15 | low | B3 | outbound types | Предположения workers-target нигде не enforced типами | open |
| B3-D16 | low | B3 | конструкторы Bot | Публичные конструкторы паникуют на env/TLS/proxy; fallible-альтернативы нет | open |
| B3-D17 | low | B3 | RetryAfter penalties | Штрафы всегда следуют scope запроса (задокументированная временная политика) | open |
| B1-D01 | **high** | B1 | crates/teloxide-core/src/types/reaction_type.rs:8-35; message_origin.rs:10-47; background_type.rs:11-17; chat_member.rs:25; единственный fallback message_entity.rs:380 | 34 из 35 internally-tagged enum без unknown-fallback; один новый TG-дискриминатор ломает декодирование всего объекта (Update деградирует в `Error(Value)`) | open |
| B1-D02 | medium | B1 | unique_json_value.rs:8-14,112-119; rich_message.rs:97,212,543; input_message_content.rs:79-88 | Отклонение дубликатов ключей только на UniqueJsonValue-путях; RichText/RichBlock plain Value — last-wins молча; legacy-поля InputMessageContent перезаписываются | open |
| B1-D03 | medium | B1 | update.rs:371 (единственный deny_unknown_fields); message.rs:837-846 | Unknown-поля молча теряются везде; preservation частичная (только top-level MessageApiKwargs) | open |
| B1-D04 | medium | B1 | percentage.rs:33-52; rgb.rs:76-84 vs dice.rs:15-17, background_fill.rs:41-55 | Числовые диапазоны enforced несогласованно (Percentage/Rgb строго; Dice/Birthdate/StarAmount — только документация) | open |
| B1-D05 | medium | B1 | user.rs:69-71; bot_full_info.rs:69-101; message.rs:3398-3440; story.rs:29-32 | URL-хелперы `parse().unwrap()`/`expect` от невалидированного username → паника + query/path-инъекция | open |
| B1-D06 | medium | B1 | message_origin.rs:14,22,30,41 | Отсутствующий `date` молча становится epoch 1970 (`#[serde(default)]` на non-Option); в файле нет тестов — **ИСПРАВЛЕНО между базами по ревью B1 (`default` убран + тесты на 60ef6e74)** | false_positive (fixed) |
| B1-D07 | medium | B1 | input_message_content.rs:28-36,101-153 | Exclusivity legacy-форм не enforced; Text молча побеждает Location-поля | open |
| B1-D08 | medium | B1 | unique_json_value.rs:117,225-234; message.rs:296; update.rs:715 | JSON-центричные ручные декодеры (hardcode `human_readable`); реконструкция чисел — приватный протокол `$serde_json::private::Number` | open |
| B1-D09 | medium | B1 | input_file.rs:193-199,569-594 | Shared-reader InputFile буферизует весь ридер в RAM без лимита (OOM/DoS-вектор) | open |
| B1-D10 | medium | B1 | input_file.rs:46-50,208-221 | Attach-id нестабилен между pre-init клонами; override имени не сбрасывает id; Eq игнорирует id | open |
| B1-D11 | medium | B1 | message_entity.rs:338-381 | `Unknown`-сущность не хранит ни tag, ни payload; round-trip переписывает type в "unknown", теряя поля (не тестировано) | open |
| B1-D12 | low | B1 | message.rs:296; rich_message.rs:97-111; Utf16OffsetMap | Буферизация всего payload на каждом уровне dispatch; offset map пересобирается на каждый вызов | open |
| B1-D13 | low | B1 | message.rs:1; update.rs:1; inline_query_result.rs:1 | `large_enum_variant` подавлен file-wide в 3 крупнейших enum; boxing несогласованен | open |
| B1-D14 | low | B1 | chat_id.rs:94-105 | `BareChatId::to_bot_api` мёртв в production, держится `#[allow(unused)]` ради тестов | open |
| B1-D15 | low | B1 | дерево модулей types.rs; `#[path]` в соседях | 3 policy-модуля не объявлены в дереве types.rs, тянутся через `#[path]` | open |
| B1-D16 | low | B1 | 15 TODO/FIXME в types/**; stale IR comment dice.rs:34-36 | Нетриажированные маркеры, включая известный баг sender_chat (message.rs:4401) и устаревшую ссылку на schema.ron | open |
| B1-D17 | low | B1 | types.rs:487; until_date.rs:99 | Опечатка «timestump» в строке ошибки, запинена тестом | open |
| B1-D18 | low | B1 | JsonSchema только под `cfg(test)` (220 файлов) | Downstream никогда не сгенерирует схемы; асимметрия атрибутов False/True | open |
| B1-D19 | low | B1 | chat_action.rs:5-56; ни одного #[non_exhaustive] | Каждый новый TG-вариант/поле ломает downstream; compat-решение не зафиксировано | open |
| B1-D20 | low | B1 | keyboard_button.rs:232-238; transaction_partner.rs:139-166; paid_media.rs:97-100 | Hot-path хелперы глубоко клонируют вместо borrow | open |
| B1-D21 | low | B1 | update.rs:96-97,233 vs redacted Debug в message.rs | Derived Debug у `UpdateKind::Error(Value)` печатает полный payload (может включать credential-поля) | open |
| B1-D22 | low | B1 | chat_id.rs:66-79,109-114 | `ChatId::to_bare` угадывает тип пира для out-of-range id (включая i64::MIN, 0) | open |
| B1-D23 | low | B1 | rich_message.rs:174-408 | Таблица rich-text на 28 вариантов — 4 параллельных ручных списка (риск drift) | open |
| B7-D01 | **high** (скорректировано ревью: SQLite подтверждён пробой; PG доказан по исходникам sqlx-core 0.9.1 — возврат в пул = только ping, проходит внутри открытой/абортированной tx; Turso-половина опровергнута — WAL-drop чист) | B7 | crates/teloxide-storage/src/sqlite_v2.rs:429, postgres_v2.rs:403-412 (сырой `BEGIN`, нет Drop) | `SqliteTx`/`PgTx` используют сырой BEGIN вместо sqlx::Transaction: дропнутая транзакция возвращает соединение в пул с открытой транзакцией; симптомы ротируются (BEGIN на busy-lock, `database is locked`, in-tx autocommit reads) | open |
| B7-D02 | medium (расширен ревью) | B7 | sqlite_v2.rs, postgres_v2.rs autocommit acquire; v2.rs:58-60 deadline_unix_ms | `Instant::now() + ttl` паникует на Duration::MAX *после* записи lease-строки (проба: panic + fencing=2); дополнительно `deadline_unix_ms` врапается на ВСЕХ бэкендах включая renew (проба: renew(u64::MAX мс) → Ok(true), лиз уже в прошлом, конкурент проходит) | open |
| B7-D03 | medium | B7 | V2 transaction backends | Контракт транзакций расходится по бэкендам; in-flight ops могут выполниться после commit | open |
| B7-D04 | medium | B7 | legacy redis_storage remove_dialogue | `unreachable!` + непроверенная индексация → panic-путь — **ОПРОВЕРГНУТ на текущей базе ревью B7** (недостижимо на 60ef6e74) | false_positive (fixed) |
| B7R-01 | medium | B7-review | Tx drop-пути sqlite_v2/postgres_v2 | Триггер D01 шире: failed/cancelled commit, rollback, begin тоже отравляют пул | open |
| B7R-02 | low | B7-review | документация TursoTx | Утверждение о drop-rollback не обосновано для raw BEGIN | open |
| B7R-03 | low | B7-review | trace_storage.rs | observe/recover не логируются; update форматирует до записи | open |
| B7R-04 | low | B7-review | legacy PG open | Legacy PG `open` гоняется сам с собой (гонку V2 уже починил) | open |
| B7R-05 | low | B7-review | recovery legacy SQLite | Recovery может паниковать на stateful Serializer | open |
| B7R-06 | low | B7-review | чтения Turso | Молча читает non-BLOB значения как отсутствующие | open |
| B7-D05 | medium | B7 | обработка путей SQLite | Префикс `file:` молча становится буквальным именем файла; URI-параметры игнорируются (проба создала файл `file:probe3?mode=memory`) | open |
| B7-D06 | medium | B7 | V2 versioned store | Неограниченное удержание tombstones/поколений; GC/compaction нет | open |
| B7-D07 | medium | B7 | варианты StorageError | Мёртвые `NotFound`/`LeaseLost`; server detail течёт в `Backend` несогласованно | open |
| B7-D08 | low | B7 | парсинг ответов redis_v2 | Паники на коротких массивах; тихие дефолты при ошибках парсинга | open |
| B7-D09 | low | B7 | lease expiry (распределённые бэкенды) | Expiry сравнивает клиентские часы | open |
| B7-D10 | low | B7 | реализации бэкендов | Дублирующиеся autocommit/Tx реализации уже расходятся | open |
| B7-D11 | low | B7 | токены/lease InMem | Подделываемые токены; fencing с 0; семантика токенов несогласована между бэкендами | open |
| B7-D12 | low | B7 | Cargo features | Мёртвая legacy-фича `sqlx`; Cloudflare-фича молча no-op вне emscripten | open |
| B7-D13 | low | B7 | входы V2/serializer | Нет лимитов размеров значений и serializer-входа | open |
| B7-D14 | low | B7 | конфигурация пулов/таймаутов | Неявная и несогласованная между бэкендами | open |
| B7-D15 | low | B7 | тест capabilities InMem | Тест падает на bare Wasm | open |
| B2-D01 | **high** | B2 | crates/teloxide-core/src/payloads/replace_sticker_in_set.rs:9; payloads/edit_ephemeral_message_media.rs:8; bot/api.rs:1357,2209 (на базе) | Два payload объявляют `MultipartPayload`, но `Bot` маппил их в `JsonRequest`: новый файл уходит висячим `attach://` без байтов. **origin/next: ReplaceStickerInSet исправлен в MultipartRequest (:1357); EditEphemeralMessageMedia всё ещё JsonRequest (:2209)** | open (частично исправлен позже базы) |
| B2-D02 | medium | B2 | adaptors/parse_mode.rs:64-82,139-177; erased.rs:47-55; requests/request.rs:67-76 | `DefaultParseMode::send_ref` клонирует весь запрос, нарушая no-copy контракт send_ref; требует Clone на 36 типов; ломает стек `.erase().parse_mode()` | open |
| B2-D03 | low (скорректировано ревью B2 с medium: аудит полей оставляет только log_out/close) | B2 | adaptors/cache_me.rs:31-37,102-116 | CacheMe инвалидирует только на set_my_name/set_my_settings; после log_out/close закэшированный Me отдаётся бессрочно | open |
| B2R-01 | **high** | B2-review | validation.rs:795; bot/api.rs:2188 (MultipartPayload impl отсутствует вовсе) | `EditEphemeralMessageText`: валидация разрешает любой источник, но JsonRequest и нет multipart impl ⇒ висячий attach:// **без пользовательского workaround** | open |
| B2R-02 | low | B2-review | throttle retry loop | `RetryAfter=0` → плотный бесконечный retry-цикл (усилитель B2-D09) | open |
| B2R-03 | low | B2-review | payloads/send_invoice.rs:44; create_invoice_link.rs:36; adaptors/trace.rs | Verbose-trace печатает также `provider_token`, не только secret_token (расширяет B2-D13) | open |
| B2-D04 | medium | B2 | requests/validation.rs:849-855,935-953; payloads/send_message.rs:19 | Локальная валидация покрывает 24/205 payload; локально проверяемые ограничения длин/диапазонов не проверяются (пустой EditMessageText без rich проходит) | open |
| B2-D05 | medium | B2 | requests/validation.rs:360-681,1090-1118 | Неограниченная рекурсия в rich-валидации → stack overflow (abort) до stacker-guarded сериализации | open |
| B2-D06 | medium | B2 | adaptors/erased.rs (2 995 строк) | Тройное перечисление 205 методов; ErasedRequester/ErasedRequest никогда не Send/Sync; юнит-тестов в файле нет | open |
| B2-D07 | low | B2 | adaptors/parse_mode.rs:349,461-479 | AnswerGuestQuery исключён из DefaultParseMode без указанной причины/теста | open |
| B2-D08 | low | B2 | adaptors/cache_me.rs:99,328,359-368 | HasPayload у CachedMeRequest возвращает dummy payload, не связанный с реальным запросом | open |
| B2-D09 | low | B2 | adaptors/throttle_compat/request.rs:246-307; settings.rs:94 | Throttle retry безлимитен по умолчанию; fallback при смерти актора шлёт без троттлинга (задокументированная legacy) | open |
| B2-D10 | low | B2 | adaptors/cache_me.rs:71,341,350,497; throttle_compat.rs:322-483 | Panic-пути: unwrap на RwLock; user callback под мьютексом → poison-каскад | open |
| B2-D11 | low | B2 | requests/request.rs:105-131; Cargo.toml:43 vecrem; throttle_compat.rs:9-12 | Мёртвые закомментированные Either impl; неиспользуемая фича vecrem; stale «25 методов» при фактических 27 | open |
| B2-D12 | info | B2 | payloads/get_chat_member_count(s).rs; kick/ban | Алиасы TG дублируют поверхность в каждом адапторе (зеркало upstream; цена поддержки) | open |
| B2-D13 | low | B2 | adaptors/trace.rs:25,343-352; payloads/set_webhook.rs:37-38 | Verbose-трейс печатает secret_token в Debug payload полностью | open |
| B2-D14 | low | B2 | requests/multipart.rs:84-106 vs json.rs:83-95 | Bounds у Deref для MultipartRequest строже, чем у JsonRequest (асимметричный API) | open |
| B5-D01 | **high** | B5 | crates/teloxide/src/dispatching/dispatcher.rs (for_each_concurrent(None)) | Суммарная конкурентность и число воркеров безлимитны по умолчанию; глобальный лимит — opt-in фича, не в `full`. Всё ещё в origin/next (feature-gated `update_queue_limit`) | open |
| B5-D02 | medium | B5 | каналы воркеров dispatcher | Апдейты, буферизованные в канале мёртвого воркера, молча теряются и могут обгоняться | open |
| B5-D03 | medium | B5 | исполнение хендлеров dispatcher | Нет таймаута хендлера/grace shutdown: один зависший хендлер вешает ключ → цикл → shutdown | open |
| B5-D04 | medium | B5 | dispatch future + ShutdownToken | Отмена dispatch-future «кирпичит» Dispatcher, утекает detached workers (ср. B6-D08) | open |
| B5-D05 | medium | B5 | дефолтные logging handlers | Дефолтное логирование печатает полные payload апдейтов | open |
| B5-D06 | medium | B5 | пути дропа в dispatcher | Часть путей дропа обходит error policies (panic дистрибуции, карантин malformed, ошибки dialogue storage) | open |
| B5-D07 | medium | B5 | distribution key vs dialogue key | Порядок молча зависит от совпадения кастомного distribution key с dialogue key | open |
| B5-D08 | low | B5 | builder worker_queue_size | `worker_queue_size(0)`/huge принимается, паникует в dispatch loop — **ОПРОВЕРГНУТ ревью B5: исправлено (`config_limits.rs:3-5`, `try_worker_queue_size` dispatcher.rs:170-179, тесты проходят)** | false_positive (fixed) |
| B5-D09 | low | B5 | удержание idle-воркеров | Retention по монотонному историческому пику; stale-пригодный cleanup; последовательные await в loop | open |
| B5-D10 | low | B5 | dialogue get_or_default | Публичный `get_or_default` может вернуть иное значение, чем сохранил (Lean доказан только на u64 instance, B9) | open |
| B5-D11 | medium | B5 | атомарность `enter` в dialogue | Зависит от бэкенда; `Unsupported` fallback неатомарен на miss, зависает на undecodable | open |
| B5-D12 | low | B5 | паники error/default handlers | Мисклассифицируются как паники хендлеров | open |
| B5-D13 | low | B5 | задача ctrl-c handler | Утекает на каждый построенный dispatcher, может молча умереть | open |
| B5-D14 | low | B5 | bootstrap dispatch_with_listener | Bootstrap-паники; тихие перезаписи зависимостей Me/Bot | open |
| B5-D15 | low | B5 | обработка каждого апдейта | Клон DependencyMap на апдейт; подписка watch на итерацию; клоны значений фильтров | open |
| B5-D16 | low | B5 | доки/мёртвая поверхность | Stale доки; мёртвый `stack_size`; непрозрачный DefaultKey; cloudflare/turso без re-export | open |
| B5-D17 | low | B5 | backoff.rs | Нет jitter; ретраи синхронизированы между поллерами | open |
| B5-D18 | low | B5 | LoggingErrorHandler | Логирует eager, до poll future | open |
| B9R-01 | medium | B9-review | .github/workflows/downstream-compat.yml | Мутабельный `ref = "main"`, compile-only, fail невидимы под continue-on-error | open |
| B9R-02 | medium | B9-review | release-package-preflight.yml | `cargo package --list` только для 4/8 крейтов; архив не строится | open |
| B9R-03 | medium | B9-review | использование Rust-кэша в workflows | Незащищённое сохранение Rust-cache из PR против guarded Lake-cache (путь отравления не оценён) | open |
| B9R-04 | low | B9-review | governance репозитория | Нет CODEOWNERS; gate-скрипты исполнимы из PR | open |
| B9R-05 | low | B9-review | .github/workflows/ci.yml | Нет `timeout-minutes` ни в одном месте главного CI workflow | open |
| B9R-06 | low | B9-review | fuzz/ corpus | Corpus не персистится между CI-запусками | open |
| B9R-07 | low | B9-review | merge_group / master-push ноги | Пробелы покрытия merge queue и master-push | open |
| B9R-08 | low | B9-review | глубина feature-matrix | Глубина `--each-feature` check-only — только для teloxide-core | open |
| B5R-01 | low | B5-review | пути отмены воркеров после #771/#774 | Path-dependent семантика отмены (idle-cleanup абортит, shutdown-drain на хосте detach'ит, Emscripten абортит везде); abort busy-воркера в receive-window без репорта | open |
| B5R-02 | low | B5-review | dispatcher.rs:408-410,1019 | Ctrl-C спавнится в `build()`; паникует вне рантайма | open |
| B5R-03 | low | B5-review | distribution.rs:34-36; get_chat_id.rs:23-27 | Апдейты `business_connection` вне ordering и dialogue, недокументировано | open |
| B5R-04 | low | B5-review | stop.rs:62-71; dispatcher.rs:641 | Паникующий waker теряет wakeup'ы, может убить dispatch loop | open |
| B5R-05 | low | B5-review | dispatcher.rs:1320-1322 | Безлимитный `mem::forget` неизвестных panic payload'ов без метрики | open |
| B8-D01 | medium | B8 | crates/teloxide-auth/src/oidc.rs:132-222 | Входы OIDC token/JWKS без лимитов до аллокации (полный parse+decode раньше caps) | open |
| B8-D02 | low | B8 | oidc.rs:162-175 | Нет минимума RSA-модуля/exponent sanity в OIDC loader | open |
| B8-D03 | low | B8 | oidc.rs:274-283 | Trait verify для OIDC молча принимает `expected_nonce = None` | open |
| B8-D04 | low | B8 | identity.rs:105-116 | `random_token(0)` возвращает пустую строку; побайтовые RNG-вызовы и hex-String | open |
| B8-D05 | medium | B8 | oauth.rs:836,1040,1067-1081,1147-1150 | Хэши семейства токенов растут append-only навсегда; ротация O(n), жизнь O(n²) | open |
| B8-D06 | medium | B8 | oauth.rs:846-858,976-978,1067-1081 | Revocation side-effects глотают ошибки (`let _ =`); superseded access token остаётся валиден | open |
| B8-D07 | low | B8 | oauth.rs:806-818 | Auth code минтится до take-once CAS → orphan CodeRecord при poll-всплесках | open |
| B8-D08 | low | B8 | oauth.rs:676-705,778-799,1321-1325 | Три записи неатомарно; pending record без expiry → Pending навсегда | open |
| B8-D09 | low | B8 | oauth.rs:1135-1180 | Хэши дописываются до insert токенов → висячие хэши/полу-пары при сбое | open |
| B8-D10 | low | B8 | axum_adapter.rs:313-322 | «Unreachable» fallback в `/authorize` конкатенирует code/state без кодирования в redirect | open |
| B8-D11 | low | B8 | oauth.rs:68-91,1298-1301 | OAuthConfig::validate: issuer не обязан быть absolute; scope-токены не валидируются | open |
| B8-D12 | low | B8 | error.rs:3-4,77-78 | Док обещает не встраивать stored records; Display Storage встраивает ошибку бэкенда | open |
| B8-D13 | info | B8 | axum_adapter.rs:145-159; rmcp_adapter.rs:157-168 | Парсинг Bearer дублирован дословно; нет RFC6749 Basic auth; PKCE charset строже RFC7636 | open |
| B8-D14 | medium | B8 | macros command.rs:56-66; command_name.rs:6-8; bot_commands.rs:211-219 | Нет валидации финального неймспейса команд (дубли/коллизии проходят молча) | open |
| B8-D15 | medium | B8 | command_enum.rs:55-63; command.rs:68-71; bot_commands.rs:196-208 | prefix/separator/command_separator не проверяются (пустые/@ ломают семантику парсинга) | open |
| B8-D16 | low | B8 | command_attr.rs:97,101-127,200-206; fields_parse.rs:136-138 | Бедные диагностики: пропущенные ключи, безымянная ошибка дубля, тихий join description, бесполезный span | open |
| B8-D17 | low | B8 | bot_commands.rs:20-30 | Любая ошибка proc-macro-crate маппится в `::teloxide` → каскад unresolved-path ошибок | open |
| B8-D18 | low | B8 | bot_commands.rs:210; fields_parse.rs:126,150,187 | Generated parse всегда аллоцирует owned args на сообщение | open |
| B8-D19 | info | B8 | attr.rs:26-34,208-234 | Долг syn-1-era парсера: TODO, закомментированный expect_path, шутливые диагностики | open |
| B8-D20 | medium | B8 | moderation lib.rs:40-60,396-1008 | `TargetRef` pub-варианты обходят валидацию (User(-5)); исполнители берут сырой i64 | open |
| B8-D21 | medium | B8 | moderation lib.rs:373-379,928-1006 | Дубли target id в батче не отклоняются → эффект Telegram срабатывает дважды | open |
| B8-D22 | medium | B8 | moderation lib.rs:714-723,827-836,971-1005 | Ошибки finish в revoke/undo абортят батч, теряя частичные исходы; restriction executor продолжает | open |
| B8-D23 | medium | B8 | moderation lib.rs:962-998 | Окно отмены между start/finish вешает Processing навсегда; контракта восстановления нет | open |
| B8-D24 | low | B8 | moderation lib.rs:792-842,938-970 | Expiry/действия из стора доверяются без сверки с preparation | open |
| B8-D25 | low | B8 | moderation lib.rs:95-135 | Конструкторы BatchTarget без валидации; «normalized» username не нормализуется | open |
| B8-D26 | low | B8 | moderation lib.rs:20-35,619-931 | Таксономия ошибок несогласована (Store vs InvalidInput); нет source(); пустые батчи не short-circuit | open |
| B8-D27 | info | B8 | moderation lib.rs:5-7,538-548 | Мёртвая поверхность SenderChat; инварианты snapshot для undo не заявлены | open |
| B8-D28 | **high** | B8 | renderer html.rs:72-74,123-139 | `html::link` не экранирует `"` в URL → attribute breakout (probe-verified) | open |
| B8-D29 | medium | B8 | renderer markdown.rs:84-96,101-103 | Label в `markdown::link` дословно → breakout через `](` подделывает destination (probe-verified) | open |
| B8-D30 | medium | B8 | render/tag.rs:187; render.rs:110,147-148 | Renderer паникует на враждебных сущностях: ilog10(0), overflow offset+length (probe-verified) | open |
| B8-D31 | medium | B8 | render/tag.rs:58-66; render.rs:113,184-186 | Zero-length/out-of-range сущности эмитируют сфабрикованные теги (probe-verified) | open |
| B8-D32 | medium | B8 | render.rs:154-182; render/markdown.rs:24 | Markdown code/pre избыточно экранируется (противоречит собственному escape_code; портит код) | open |
| B8-D33 | low | B8 | markdown/link_destination_policy.rs:2-4; render/markdown.rs:101-120 | Политики destination расходятся; сырые space/newline/controls в destination; newline в lang ломает fence | open |
| B8-D34 | medium | B8 | render/markdown.rs:79-94 | CustomEmoji id / DateTime format без экранирования в tg:// destination (probe-verified) | open |
| B8-D35 | low | B8 | render.rs:93-108; render/tag.rs:154-201 | Perf-nits: пересканирования на blockquote, String на тег, clone на тег, expect на overflow | open |
| B8-D36 | medium | B8 | statistics reputation.rs:3-6,16-43,124-148 | Reputation loader игнорирует задокументированный whitelist FEATURES_V1/V2 | open |
| B8-D37 | low | B8 | reputation.rs:47-65,152-158 | Pub-поля допускают инъекцию NaN; overflow насыщает sigmoid ложно | open |
| B8-D38 | low | B8 | engagement.rs:10-50 | Входы engagement не валидируются (ratios >1, невозможные тройки) | open |
| B8-D39 | low | B8 | engagement.rs:55-86,139-177 | retention_table выделяет Vec на когорту без лимита; cumulative_returns пересканирует всех×дни | open |
| B8-D40 | low | B8 | sentiment.rs:39-51; storage.rs:433-575 | Overflow паники (debug)/wrap (release) на экстремальных счётчиках | open |
| B8-D41 | low | B8 | sentiment.rs:54-144 | Точное строковое сопоставление emoji (skin tones/ZWJ/пробелы → Unknown); линейные сканы + аллокации | open |
| B8-D42 | medium | B8 | statistics storage.rs:35-39,322-575 | Hotspots масштаба: O(N²) authors-index CAS Vec, перекодирование всей истории, последовательные get | open |
| B8-D43 | low | B8 | storage.rs:341-451; format.rs:10-30; train_reputation.py:5 | Таксономия смешивает caller/backend ошибки; диапазоны без валидации; grapheme-split; неверный счётчик в доке | open |
| B4-D01 | medium | B4 | crates/teloxide-core/src/serde_multipart/mod.rs:13-15; unserializers/ | Осиротевший модуль unserializers: не объявлен, нет подмодулей, макрос не определён, тест мёртв | open |
| B4-D02 | medium | B4 | serde_multipart/mod.rs:50-65; serializers.rs; types/input_file.rs:575-593 | Нет лимитов до материализации в multipart (вложения, JSON-части, shared reader) | open |
| B4-D03 | medium | B4 | serde_multipart/mod.rs:108-115; integration_tests.rs:834-855 | Дубли имён частей для post-init клонов нарушают инвариант exactly-one-part | open |
| B4-D04 | medium | B4 | serde_multipart/mod.rs:33-47; requests/multipart_payload.rs:15-117 | Собранные вложения не сверяются с сериализованными attach:// id | open |
| B4-D05 | medium | B4 | ron_check.rs:414-440,722-739; rust_types_check_codegen.rs:1559-1669 | Слепые зоны schema-check запинены как проходящие тесты (enum/диапазоны/bool/union не проверяются) | open |
| B4-D06 | low | B4 | schema_overrides.json patch_ty vs patch.rs:264-320 | Таблица patch_ty продублирована; JSON-копия только provenance, теста эквивалентности нет | open |
| B4-D07 | low | B4 | payloads/codegen.rs:1519-1545; rustfmt.toml | Детерминизм держится на маскировке rustfmt порядка HashSet | open |
| B4-D08 | low | B4 | codegen.rs:72 | TELOXIDE_CODEGEN_WRITE=0 тоже включает write mode (проверка по presence) | open |
| B4-D09 | low | B4 | codegen.rs:146-166; local_macros.rs:2170-2177 | min_prefix паникует на префиксных именах параметров; to_uppercase на пустой строке | open |
| B4-D10 | low | B4 | schema_from_ir.rs:49-71,280-440 | Тихие фолбэки («?») в IR lowering выбрасывают ошибки malformed-входа | open |
| B4-D11 | low | B4 | schema_from_ir.rs; convert.rs:3-5; codegen.rs:146-149 | Мёртвый/дублированный код генератора (discarded is_multipart_param, unread notes/categories, to_uppercase дважды, алгоритм ~100 строк дважды) | open |
| B4-D12 | low | B4 | patch.rs:190-204; codegen.rs:123-135 | Doc-патчи молча ломаются при drift; непрозрачные паники маркеров; опечатка | open |
| B4-D13 | low | B4 | types/input_file.rs:367-377,409-412,561-566; errors.rs:47-71 | Ошибки IO становятся in-stream upload ошибками; wasm unsupported-source мисклассифицирован | open |
| B4-D14 | low | B4 | rust_types_check_codegen.rs:1025-1162; codegen.rs:37,151-156 | Тесты schema-check читают файлы вне крейта; хардкод ../../rustfmt.toml | open |
| B4-D15 | low | B4 | docs/development/bot-api.md:7-8; tools/bot-api-dom/README.md | Stale runbook называет удалённые schema.ron/custom_v2.json источниками истины | open |
| B1R-01 | low | B1-review | input_file.rs:600-601 (expect'ы); assert в max_quantity | Panic inventory в B1 неполон (пропущены expect'ы + недокументированный assert) | open |
| B1R-02 | low | B1-review | file.rs:91-97 | Вторая фабрикация default: `FileMeta.size = u32::MAX` | open |
| B1R-03 | low | B1-review | types (explicit-null эмиттеры, TopicId(i32), Vec-аллокации files()) | Найдено на старой базе, **исправлено ребазой** по ревьюеру — исключено | false_positive (fixed) |
| B1R-04 | low | B1-review | types.rs:482 («choro»); sticker.rs:98 (self-ref) | Две doc-опечатки, пропущенные B1 | open |
| B1-D01-note | high (скорректированный счёт) | B1-review | 35 tag-атрибутов / 29 файлов; 4 сайта уже защищены; ≈29 enum без fallback, ≈21 incoming-reachable | «34 из 35» у B1 скорректировано ревьюером; severity high устоял | open |
| B1-D05-note | medium (скорректирован) | B1-review | user.rs и др. | parse().unwrap() практически недостижим как краш (WHATWG кодирует); дефект семантический (injection) + реальная паника в BotFullInfo::username() | open |
| B8R-01 | medium | B8-review | имена регистрации макросов | Дубли registration-имён при разных префиксах (проба `[foo, foo]`) — остаток B8-D14 | open |
| B8R-02 | low | B8-review | валидация prefix в макросах | Невалидируемый `prefix` (`@` → недостижимая команда) — остаток B8-D15 | open |
| B8R-03 | medium | B8-review | renderer try_new | try_new не проверяет TG-правила вложенности (crossing, bold>code, nested blockquote — пробы Ok) | open |
| B8R-04 | low | B8-review | формат DateTime в renderer | Формат не валидируется по TG regex `r|w?[dD]?[tT]?` | open |
| B8R-05 | low | B8-review | port payload moderation | Port payloads сверх BatchTarget без валидации (остаточный класс B8-D25) | open |
| B8R-06 | low | B8-review | лимиты CAS-retry в auth (4/4/4/16/16) | Несогласованные бюджеты ретраев → 500 при контеншне | open |
| B4R-01 | medium | B4-review | patch.rs DOC_PATCHES (кейс getFile bot_api_ir.json:7952; текст addStickerToSet отсутствует; &lt;-эскейпинг) | Оба `Patch::Replace` уже мертвы сегодня (live-инстанс B4-D12) | open |
| B4R-02 | medium | B4-review | schema-гейты ron_check/api_schema | Оба гейта однонаправлены: лишние params/fields и stale override-ключи невидимы | open |
| B4R-03 | low | B4-review | local_macros.rs:2186-2188 workaround BCI | Мёртвая BCI-ветка; дубли генераторов уже разошлись (workaround только в одной копии) | open |
| B4R-04 | medium | B4-review | checker-side lowering api_schema | Тихие фолбэки на стороне чекера; malformed object kind молча стирает объект | open |
| B4R-05 | medium | B4-review | multipart Content-Disposition (probe) | Контролируемые пользователем имена InputFile попадают в multipart-заголовок с целым CR/LF (header injection) | open |
| B4R-06 | low | B4-review | поиск маркеров replace_block | Не находит маркеры в CRLF-чекауте; нет EOL-пина (.gitattributes отсутствует) для сгенерированных файлов | open |

## Факты, подтверждённые координатором (выборочные проверки, 2026-12-14)

- `crates/teloxide-core/src/lib.rs:79` и `crates/teloxide/src/lib.rs:129`:
  `#![forbid(unsafe_code)]` в обоих главных крейтах — любой `unsafe` в
  остальном workspace находится вне этой гарантии и аудируется по крейтам (B8).
- `crates/teloxide-core/src/lib.rs:80`: deny `missing_docs` закомментирован
  (`//#![deny(missing_docs)]`) — полнота документации публичного API в core
  не enforced компилятором. Кандидат в дефекты (low/documentation).
- Основной checkout `~/Projects/teloxide-fork` содержит 47 незакоммиченных
  изменённых файлов (2 301 вставка), не относящихся к этому аудиту, —
  сохранены нетронутыми; аудит ведётся из чистого worktree на `00e24f93`.
