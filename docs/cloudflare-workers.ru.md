# Поддержка Cloudflare Workers (линия 0.21.1)

Статус: экспериментальная, опциональная. Основной поддерживаемой
целью остаётся native (см. `STABILITY.md`). Ниже описана доказанная
на этой ветке поверхность Workers по уровням доказательств:

- **COMPILES** — `cargo check` проходит для цели.
- **LINKS** — связываемый бандл/rlib собирается.
- **RUNTIME PASS** — успешно выполнено в указанной среде.
- **UNSUPPORTED** — явно отклоняется или недоступно; библиотека
  возвращает диагностику (`Unsupported`, флаги `capabilities()`),
  а не молчаливый fallback.

## Цели и тулчейны

| Цель | Тулчейн | Состояние |
|---|---|---|
| `wasm32-unknown-emscripten` + патченый Tokio от Cloudflare | beta-2026-12-05 (коммит `a9eafdc71`), Emscripten 7.0.0 через worker-build, Tokio `1.54.1-cf.emscripten@139555e3`, патченый Reqwest 0.13.5 (Fetch) | **RUNTIME PASS** в локальном workerd (Miniflare): Bot/Dispatcher, SQLite DO, конкурентные Fetch/TCP |
| `wasm32-unknown-unknown` | закреплённый nightly-2026-04-01 репозитория | **COMPILES** для минимального и расширенного профилей; plain Node-проба PASS только для storage/auth логики. HTTP-рантайм **НЕ ПРОВЕРЕН** (штатного HTTP-бэкенда в этой среде нет; для Workers используйте Emscripten-лейн) |
| native (хост) | nightly-2026-04-01 / stable | **RUNTIME PASS** — полные native-тесты; workers cfg не меняет native defaults |

Штатный crates.io Tokio не компилирует Emscripten+workers конфигурацию
(`Features net,process,signal are not supported on
wasm32-unknown-emscripten`, mio cascade). Патчи живут только в
`experiments/cloudflare-tokio/Cargo.toml` и никогда не копируются в
манифесты workspace; native resolution не затрагивается.

Примечание: wasm cfg-гейты ключируются по `target_arch = "wasm32"`,
поэтому `wasm32-wasi` попадает под те же гейты; сам `wasm32-wasi` не
поддерживается и не тестируется.

## Профили

Минимальный Workers-профиль (COMPILES на wasm32-unknown-unknown,
RUNTIME PASS на Emscripten через эксперимент):

```toml
teloxide = { version = "0.21", default-features = false, features = ["workers"] }
teloxide-core = { version = "0.17", default-features = false, features = ["workers"] }
```

Расширенный профиль (также COMPILES на wasm32-unknown-unknown):

```toml
teloxide = { version = "0.21", default-features = false, features = [
  "workers", "drafter", "macros", "throttle", "typed-reply-filter",
  "update-queue-limit", "rich-text-projection",
] }
teloxide-core = { version = "0.17", default-features = false, features = ["full"] }  # throttle, erased, cache-me, trace_adaptor
teloxide-statistics = { version = "0.2", features = ["storage"] }
teloxide-auth = { version = "0.1", features = ["storage", "oidc", "wasm-js", "axum-adapter"] }
```

Defaults, ломающие wasm, должны оставаться выключенными: `native-tls`
(TLS делает хост Fetch), `ctrlc_handler` (сигналов нет), Tokio
`rt-multi-thread` (одно-изоляционная среда), `webhooks-axum` как
listener (слушающих сокетов нет; роутер сервируйте сами, см. ниже),
sqlx/redis/turso storage-фичи.

## Модель выполнения

- **Один `LocalSet` на запрос Worker-а.** Bot-запросы на
  Emscripten+workers выполняются внутри `spawn_local`-моста; наружу
  возвращаются только owned данные, поэтому внешние request-future
  остаются `Send` (на этом настаивают dptree endpoint-ы). Прямые
  вызовы `Bot` вне скоупа запроса Worker-а — неподдерживаемая форма.
- **Только конечные listener-ы.** Long polling (бесконечный стрим)
  не имеет хоста между инвокациями. Webhook-форма: принять один
  апдейт, раздать его конечным listener-ом, дренировать, ответить.
  См. `workers-starter/`.
- **Воркеры Dispatcher-а** — локальные задачи внутри этого скоупа
  (`spawn_local`); дроп скоупа их абортит. На wasm drafter-воркер
  тоже `spawn_local` (Drafter создаётся внутри `LocalSet`).
- **Таймауты:** native-лимит 17с применяется на каждый запрос
  Fetch-пути; 10с задержка на 5xx внутри транспорта съедает большую
  часть бюджета — учитывайте для long-poll таймаутов (серверный
  long polling на Workers не используйте).
- **Никакого `unsafe impl Send` для JS-значений.** Границы `Send`
  снимаются только там, где среда доказуемо однопоточная, через
  граничные трейты `RequestFuture`/`DownloadSend`/
  `DrafterFutureSend`/`ListenerStreamSend`.

## Транспорт

- HTTPS/TLS — хоста (Fetch). Прокси, `tcp_nodelay`, connect-timeout
  и выбор native TLS на Fetch-пути не honored; `TELOXIDE_PROXY`
  там игнорируется по дизайну.
- Нет TCP/DNS API: всё, чему нужны сокеты (sqlx-драйверы, Redis
  пулы, сырой Tokio TCP вне loopback-поддержки патченого рантайма),
  — неподдерживаемо.
- Загрузки: байты из памяти, file_id и URL работают через FormData
  Fetch реализацию Reqwest. Загрузки по пути файловой системы и
  reader-ы отклоняются **до** HTTP с `Unsupported` (без скрытой
  буферизации и без молчаливых потерь). Native streaming uploads
  не изменены.
- Скачивания: стриминговые ответы проходят сквозь; локальное
  копирование файла (loopback) существует только на native.

## Хранилище

| Бэкенд | CAS | Leases/fencing | Транзакции | Статус на Workers |
|---|---|---|---|---|
| `DurableObjectSqliteStorage` (SQLite DO) | да, одним statement | да (персистентный fencing-счётчик, conditional upsert/renew/release одним statement) | **нет** (`transactions: false`; трейт не реализован) | RUNTIME PASS в workerd-пробах (CAS, leases с истечением/fencing через рестарт); только Emscripten (`cloudflare-sqlite-storage`) |

Транзакции на DO-бэкенде не реализованы: workerd `SqlStorage.exec` отклоняет `BEGIN IMMEDIATE`, а `transactionSync` недоступен из `open(SqlStorage)` с текущими биндингами worker-крейта. Буферизованная эмуляция также не предлагается: неудачный replay при коммите мог бы оставить применённый префикс (нарушение retry-whole-transaction), а транзакционный lease выдавал бы предсказанный fencing-токен до коммита. Используйте autocommit conditional-операции (CAS/leases); настоящая атомарность — follow-up с `Storage`-handle, raw-мостиком `transactionSync` и durable-монотонным fencing через commit/rollback.
| `InMemKvStorage` | да | `Unsupported` на голом wasm | да (snapshot) | COMPILES; есть native unit-тесты, wasm-рантайм НЕ ПРОВЕРЕН — летуче, leases без монотонных часов неподдерживаемы |
| `TursoKvStorage` | да | да | да | COMPILES (компиляция проверяется в CI-матрице, только компиляция); нужен локальный файл — **неподдерживаемо в Workers** |
| SQLite/Postgres (sqlx) | да | да | да | **UNSUPPORTED** (не компилируется: mio/openssl; TCP-драйверов в Workers нет) |
| `RedisKvStorage` | да | да (Lua) | нет | **UNSUPPORTED** (mio; TCP-пул) |
| D1 | — | — | — | **ОТСУТСТВУЕТ** (реализации нет) |

Legacy dialogue storage (фича `dialogue`) компилируется на
wasm32-unknown-unknown; DO-адаптера диалогов пока нет — состояние
диалогов переносите своим DO-backed `Storage` или последующим
адаптером.

## Auth

- Верификация Telegram Login Widget / Mini App: чистые HMAC/SHA-256,
  COMPILES; есть native unit-тесты, wasm-рантайм (Workers) НЕ ПРОВЕРЕН
  (plain-wasm проба покрывает scopes/storage-пути).
- OAuth2/PKCE ядро (`OAuthServer` поверх `KvStorage+VersionedStorage`):
  RUNTIME PASS в workerd (полный register → authorize (PKCE S256) →
  exchange → validate поверх `DurableObjectSqliteStorage` внутри
  DO fetch-хэндлера; время задаёт вызывающий, токены не возвращаются).
  COMPILES с `wasm-js` (WebCrypto энтропия). Мульти-записные флоу —
  best-effort, не транзакционны.
- OIDC: верификация RS256 по JWKS от потребителя; discovery-fetch
  внутри крейта нет.
- Axum-адаптер: возвращает `Router` и никогда не сервируется сам;
  его axum зависимость без `http1`/`tokio` server-фич. RUNTIME PASS
  в workerd через `tower::ServiceExt::oneshot` (discovery 200,
  неизвестный роут 404, нет identity extension 401).
- RMCP-адаптер: RUNTIME PASS в workerd через tower oneshot поверх
  настоящего `StreamableHttpService` за bearer-гейтом (initialize
  без токена → 401, с minted bearer → 200, протокол 2025-03-26).
  Это handshake-проба, не сертификация MCP-conformance.

## Прикладные крейты

- `teloxide-renderer`: COMPILES (наследует core); rich-text
  projection входит в расширенный профиль и проверяется компиляцией
  в CI-матрице wasm32-unknown-unknown (как и расширенные фичи
  `teloxide` выше и `turso-storage`, только компиляция).
- `teloxide-statistics`: RUNTIME PASS (`StatsStore` поверх in-memory
  V2: ingest, дедуп повторов, проекции по авторам, cumulative returns;
  DO SQLite бэкенд для статистики отдельно не пробовался).
- `teloxide-moderation`: RUNTIME PASS для executor-flow с рукописным
  stub-стором и записывающим Telegram-портом (без реального эффекта;
  в продакшене подставляйте DO-backed порты). COMPILES на
  wasm32-unknown-unknown.
- Drafter (фича `teloxide`): RUNTIME PASS в workerd со scripted
  бэкендом внутри `LocalSet` (воркер через `spawn_local`); Telegram
  wire-бэкенды пробой не упражняются (нужен Bot API фикстур на каждое
  семейство бэкендов).
- Outbound/Throttle: RUNTIME PASS (pollable `OutboundQueue` актор
  через `spawn_local`: grant, ожидание по capacity, shutdown;
  `ThrottleCompat` актор плюс throttled fixture `sendMessage`).
- `teloxide-macros`: host-side proc-macro; генерируемый код не
  использует native-only API. Жизнеспособность downstream-wasm
  зависит от компиляции рантайм-крейта под цель.

## Зависимость dptree

Ни эксперимент, ни starter не зависят от `dptree` напрямую: оба
используют реэкспорт `teloxide::dptree`, поэтому типы хэндлеров
всегда разделяют единственную идентичность крейта, которую пинит сам
Teloxide (нет прямого реестрового пина, который мог бы разойтись во
вторую несовместимую идентичность). На этом HEAD Teloxide всё ещё
пинит реестровый `dptree = "0.5.1"`. PR #815 *пинит Teloxide на
стабильный форк dptree 0.6.0* и всё ещё открыт; форк проверен
компиляцией на wasm32-unknown-unknown и wasm32-unknown-emscripten в
scratch-крейте. После влития #815 в интеграционную линию нужно
обновить только lockfile-ы эксперимента/starter (те же пути
`teloxide::dptree`, новая разрешённая идентичность) с locked-пересборкой
и полным перезапуском проб; любое изменение API dptree 0.6 проявится
там, на пине Teloxide, а не в этих манифестах.

## Замеры (локальный workerd, это дерево)

- Бандл эксперимента (все пробы связаны): 7 231 924 Б raw /
  2 222 002 Б gzip; запуск до первого ответа ~248 мс; dispatch
  fixture round trips (50 сэмплов) p50 1.53 мс / p95 3.88 мс /
  p99 5.23 мс.
- Бандл starter-а: 3 420 423 Б raw / 1 022 995 Б gzip (размер файла; `gzip -c`)
  (`wrangler deploy --dry-run`: 3506.93 KiB total upload /
  1035.44 KiB gzip) против раннего baseline #759 — 3 493 405 Б raw /
  1 064 461 Б gzip для fixture-only бандла.
- Числа — локальные Miniflare/workerd фикстуры на одной машине, не
  продакшн-замеры Cloudflare; RSS всего процесса из проб — не память
  изолята. CPU-время пробами отдельно не меряется (только wall time
  хэндлеров).

## Starter

`workers-starter/` — минимальная production-форма Worker-а, отдаёт
только `POST /webhook`: обязательная проверка webhook-секрета
(fail-closed — незаданный/пустой `WEBHOOK_SECRET` отклоняет каждую
доставку с 503 до чтения тела и до claim-а receipt; неверный секрет —
401), идемпотентность по Durable Object receipt (для доставок с одним
апдейтом диспатч не более одного раза на `update_id`, переживает
рестарты; тела с несколькими апдейтами отклоняются с 400, а
отсутствующий `TELEGRAM_BOT_TOKEN` — 503, проверяемый до claim-а
receipt), конечный Dispatcher listener на запрос, Bot-ответ через
host Fetch. Ошибка диспатча после claim-а receipt возвращает 502, а
повторы тогда читаются как дубликаты.

Ответ receipt типизирован (`ReceiptResponse { duplicate: bool }` с
`deny_unknown_fields`): нарушение формы (нет поля, неверный тип,
лишнее поле, не-JSON) возвращает 502 явно, до любого диспатча.
Остаточная at-most-once семантика не меняется: Durable Object
вставляет receipt до ответа, поэтому битый ответ DO после claim-а
всё равно потребляет апдейт — 502 и есть сигнал этой потери, а
повторы читаются как дубликаты. Этот протокол acceptance опирается
на собственный DO-код starter-а, возвращающий ровно
`{"duplicate": bool}`. Проба starter-а покрывает обе формы потери:
конкурентные одинаковые доставки диспатчатся ровно один раз, а
падающий `sendMessage` после claim-а даёт 502 с одной попыткой,
после чего повтор читается как `duplicate: true` без второй отправки.

Receipt-ы starter-ом не чистятся никогда: каждый принятый `update_id`
остаётся строкой в единственном глобальном Durable Object
`ReceiptStore` (один горячий объект на весь трафик). Production-
деплою нужна политика pruning/retention (например DO alarms,
удаляющие receipt-ы старше окна ретраев Telegram), прежде чем это
вырастет безгранично.

Из корня репозитория:

```sh
cd experiments/cloudflare-tokio && bash setup-workers.sh   # закреплённый тулчейн, один раз
cd ../..
bash workers-starter/build-starter.sh                     # -> workers-starter/build/index.js
mkdir -p workers-starter/target/tmp
MINIFLARE_ROOT=$PWD/experiments/cloudflare-tokio \
  TMPDIR=$PWD/workers-starter/target/tmp \
  node workers-starter/probe-starter.cjs workers-starter/build/index.js
cd workers-starter        # wrangler читает wrangler.toml отсюда, а не из корня репозитория
npx wrangler deploy --dry-run   # опционально: проверка бандла без деплоя (логин не нужен)
npx wrangler secret put TELEGRAM_BOT_TOKEN
npx wrangler secret put WEBHOOK_SECRET
npx wrangler deploy
cd ..
```

(`wrangler secret put` / `wrangler deploy` требуют `npx wrangler login`
или `CLOUDFLARE_API_TOKEN`; `--dry-run` — нет. Dry-run для этой
ревизии выполнен: Total Upload 3507.18 KiB / gzip 1035.85 KiB
(wrangler 4.173.1). Только WASM starter-а: 3 420 676 байт raw /
1 023 589 gzip — сравните с бейзлайном эксперимента #759
3 493 405 / 1 064 461 в `experiments/cloudflare-tokio/README.md`.)

Регистрация вебхука с тем же секретом и проверка доставки:

```sh
curl "https://api.telegram.org/bot<TOKEN>/setWebhook" \
  -d "url=https://<your-worker>.workers.dev/webhook" \
  -d "secret_token=<WEBHOOK_SECRET>"
curl "https://api.telegram.org/bot<TOKEN>/getWebhookInfo"
```

## Миграция native-бота

1. Замените `Bot::from_env()`/polling main loop на fetch-хэндлер;
   `TELEGRAM_BOT_TOKEN` читайте из секретов Worker-а, не хардкодьте.
2. Отключите `default-features` (native-tls, ctrlc, webhooks) и
   выберите минимальный профиль выше; native defaults для native
   сборок сохраняйте target-специфичными секциями манифеста, если
   поставляете обе сборки.
3. Замените polling listener на конечный диспатч на запрос;
   long-poll таймауты неприменимы (транспортный бюджет 17с, а
   инвокация привязана к запросу).
4. Загрузки по пути файла замените на memory/file-id/URL или сначала
   заливайте в R2/KV и ссылайтесь по file id.
5. Состояние диалогов/сессий переносите в SQLite Durable Object
   (`DurableObjectSqliteStorage`) или свой DO-адаптер; DO leases
   поддерживаются, DO транзакции не реализованы
   (`transactions: false`; см. примечание в таблице хранилищ).
6. Ожидайте at-least-once доставку от Telegram: дедуплицируйте по
   `update_id` в DO до диспатча (паттерн starter-а, в объёме доставок
   с одним апдейтом — starter отклоняет batch-тела с 400 и проверяет
   конфиг вроде `TELEGRAM_BOT_TOKEN` до claim-а receipt), быстро
   подтверждайте после durable acceptance и относитесь к ошибке
   диспатча после acceptance как к задаче на сверку (starter
   сохраняет receipt и возвращает 502; повторы тогда читаются как
   дубликаты — осознанно выбирайте ack-first vs dispatch-first).
7. Порядок: DO-receipt сериализует acceptance; порядок хэндлеров
   одного чата гарантирован только внутри инвокации Dispatcher-а.
   Меж-инвокационный порядок требует DO-очереди/сессионного дизайна.
8. Наблюдаемость: Workers Logs показывают инвокации/CPU/wall time;
   не логируйте секреты и тела апдейтов.

## Лимиты платформы (официальные источники)

- Лимиты Workers (тарифы, CPU, память 128 MB/isolate, subrequests,
  размер бандла 64 MiB): <https://developers.cloudflare.com/workers/platform/limits/>
- Лимиты и цены Durable Objects:
  <https://developers.cloudflare.com/durable-objects/platform/limits/> ·
  <https://developers.cloudflare.com/durable-objects/platform/pricing/>
- Цены Workers: <https://developers.cloudflare.com/workers/platform/pricing/>

Ключевые числа бесплатного тарифа со страницы лимитов: 100 000
запросов/день, 10 мс CPU на запрос, 50 subrequests на инвокацию.
Paid снимает дневной лимит запросов и поднимает CPU до минут.
Перед планированием объёма перечитывайте страницу — числа выше
являются снимком.

## Известные ограничения / follow-up

- TDLib oracle lane типизированных внутренних ссылок и полный
  дифференциал `teloxide-url` ждут интеграции #634.
- Транзакции DO-хранилища не реализованы (см. примечание в
  таблице); DO-адаптера диалогов пока нет.
- Wire-бэкенды Drafter и Statistics поверх DO в runtime-пробах не
  упражнялись (scripted backends / in-memory storage); RMCP — только
  handshake-проба, не conformance.
- Меж-инвокационный порядок Dispatcher-а и долгоживущие фоновые
  задачи не имеют Workers-аналога; используйте DO alarms/Queues явно.
- Замеры (размер бандла, холодный старт, p50/p95) — локальные
  workerd-фикстуры, не продакшн-бенчмарки Cloudflare; RSS всего
  процесса — не память изолята.
