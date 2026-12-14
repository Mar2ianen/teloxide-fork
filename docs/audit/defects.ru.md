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
| B6-D05 | low | B6 | PollingBuilder::limit | Валидация обходится через публичные поля | open |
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
| B3-D06 | medium | B3 | net.rs:83-88; timeout_hint | Общий дефолтный таймаут 17 c управляет download/upload/long-poll; `timeout_hint` прокинут и отброшен | open |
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
| B1-D06 | medium | B1 | message_origin.rs:14,22,30,41 | Отсутствующий `date` молча становится epoch 1970 (`#[serde(default)]` на non-Option); в файле нет тестов | open |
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
