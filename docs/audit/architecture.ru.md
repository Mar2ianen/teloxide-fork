# Архитектура workspace и карта зависимостей

База: `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58`. Факты ниже — из `lib.rs`
крейтов и манифестов `Cargo.toml` на этом коммите; детали по подсистемам
заполняются из отчётов батчей B1–B9 (см. [registry.ru.md](registry.ru.md)).

## Карта крейтов

| Крейт | Роль | Ключевая публичная поверхность |
|---|---|---|
| `teloxide-core` | Привязки Telegram Bot API 10.5: типы, payloads, запросы, транспорт, outbound-шедулинг, multipart | `Bot`, семейство трейтов `Requester`, `types::*`, `payloads::*`, адапторы (throttle/trace/cache_me/erased) |
| `teloxide` | Приложение-фреймворк над core: диспетчеризация (dptree), dialogue+storage, polling/webhooks, REPL, sugar/utils, drafter | `Dispatcher`, `dispatching::*`, `update_listeners::*`, реэкспорт всего `teloxide_core::*` |
| `teloxide-storage` | Бэкенды dialogue storage + контракты Storage V2 (CAS/lease) | репозитории `StorageV2`; бэкенды: in-memory, SQLite, Postgres, Redis, Turso, Cloudflare SQLite |
| `teloxide-auth` | Ядро OAuth authorization-server, верификатор OIDC RS256, Telegram identity, адаптеры axum/RMCP | типы ошибок/identity; features `storage`, `oidc`, `axum-adapter`, `rmcp-adapter`, `wasm-js` |
| `teloxide-macros` | Proc-макросы (семейство derive `BotCommands`, `unzip`) | сгенерированный парсинг команд |
| `teloxide-renderer` | Рендеринг rich text: HTML-экранирование, MarkdownV2, render IR | HTML/Markdown-рендереры |
| `teloxide-statistics` | Вычисление engagement/reputation/sentiment + опциональная V2-персистентность | чистый вычислительный API по умолчанию (feature `render`) |
| `teloxide-moderation` | Крейт модерации из одного `lib.rs` (2 199 строк) | см. B8 |

```mermaid
flowchart TB
    subgraph apps[Downstream applications]
        A[Bot applications]
    end
    A --> T[teloxide]
    T --> C[teloxide-core]
    T --> M[teloxide-macros]
    T --> S[teloxide-storage]
    T --> R[teloxide-renderer]
    AU[teloxide-auth] --> S
    AU --> AX[axum / rmcp adapters]
    ST[teloxide-statistics] -.->|optional V2| S
    C --> TK[tokio / reqwest]
    TG[Telegram Bot API 10.5] <-->|HTTPS JSON / multipart| C
    LE[update_listeners: polling/webhooks] -->|Update stream| T
```

## Правила слоёв (проверено в исходниках)

- `teloxide-core` — `#![forbid(unsafe_code)]` (`crates/teloxide-core/src/lib.rs:79`)
  и обязан оставаться usable без `teloxide`, его dispatcher и proc-макросов
  (`crates/teloxide-core/AGENTS.md`). `teloxide` также запрещает unsafe
  (`crates/teloxide/src/lib.rs:129`) и реэкспортирует `teloxide_core::*`
  (`crates/teloxide/src/lib.rs:157`).
- Вход кодогенерации — канонический JSON IR
  `crates/teloxide-core/src/codegen/bot_api_ir.json`, воспроизводимый DOM-lane
  в `tools/bot-api-dom/`; `schema.ron` больше не существует (AGENTS.md core).
  Кодогенератор закрыт `#[cfg(test)] mod codegen` в lib.rs:137 core; детали
  генерации/нормализации: B4.
- Один канонический владелец на инвариант (корневой AGENTS.md): общая семантика
  Bot API живёт в core; framework-удобства потребляют её, не затеняя.

## Поток данных runtime (верхний уровень)

```mermaid
sequenceDiagram
    participant TG as Telegram
    participant L as update_listeners (polling/webhooks)
    participant D as Dispatcher + dptree filters
    participant H as Handler
    participant B as Bot / outbound scheduler
    participant S as dialogue StorageV2
    TG->>L: Update (getUpdates / webhook POST)
    L->>D: stream of Update
    D->>D: filter chain, dependency injection
    D->>H: invoke handler (bot, deps...)
    H->>S: load/save dialogue state (CAS)
    H->>B: send_* request (payload -> JSON/multipart)
    B->>TG: HTTPS via reqwest transport
```

## Таргеты и runtime

Основной таргет — native (tokio). Экспериментальные пути, все за features:
`workers` (Emscripten host-Fetch; features `workers` в core/teloxide),
`cloudflare-sqlite-storage` (Cloudflare Workers Durable Objects SQLite),
`wasm-js` в teloxide-auth (Web Crypto entropy для голого `wasm32-unknown`).
Детали и пробелы: [feature-target-matrix.ru.md](feature-target-matrix.ru.md), B9.
