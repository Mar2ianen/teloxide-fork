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
