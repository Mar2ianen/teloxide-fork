# teloxide-storage — dialogue storage и Storage V2

Evidence: батч [B7](../batches/B7-teloxide-storage.md) на `00e24f93`,
spot-перепроверено на `60ef6e74`. Батч прогнал lib-тесты 40/40 PASS
(фичи sqlite/dialogue/atomic/cbor/bincode) и воспроизвёл B7-D01/D02/D05
out-of-tree пробами (удалены). Бэкенды Turso/Postgres/Redis/Cloudflare в том
проходе не исполнялись.

## Архитектура

Два независимых поколения в одном крейте, без общей раскладки данных и без
миграции между ними:

- **Legacy**: трейты `Storage`/`AtomicStorage` поверх подключаемого
  `Serializer` (JSON/CBOR/Bincode). Состояние диалога по ключу chat/user.
- **V2**: репозитории `Kv`/`Versioned`/`Lease`/`Transactional` поверх
  `ScopedKey`. CAS — одиночные statement/Lua; версии — монотонные счётчики с
  tombstone от ABA; Cloudflare-бэкенд — синхронный Durable-Object SQLite с
  текстовыми revision (без f64-округления).

```mermaid
classDiagram
    class Kv {
        +get(key) Result~Option~Value~~
        +put_cas(key, value, version) Result~Version~
        +delete_cas(key, version) Result~()~
    }
    class Versioned
    class Lease {
        +acquire(key, ttl) Result~Lease~
        +renew(lease) Result~()~
    }
    class Transactional {
        +begin() Tx
    }
    Kv <|-- SqliteV2
    Kv <|-- PostgresV2
    Kv <|-- RedisV2
    Kv <|-- TursoV2
    Kv <|-- CloudflareSqliteV2
    Kv <|-- InMemV2
    Transactional <|-- SqliteTx
    Transactional <|-- PgTx
```

## Контракты (по бэкендам — таблица на 10 бэкендов в B7)

- CAS везде — одиночный statement/Lua; versioned-записи — монотонный счётчик +
  tombstone. SQL полностью параметризован (проверено батчем: инъекций нет;
  единственный динамический DDL — literal-список триггеров legacy SQLite).
- Lease expiry на распределённых бэкендах сравнивает клиентские часы (B7-D09) —
  допущение, заявленное в коде, не доказательство.
- Семантика транзакций расходится по бэкендам (B7-D03); `SqliteTx`/`PgTx`
  используют сырой `BEGIN` вместо `sqlx::Transaction` (B7-D01, high):
  дропнутая транзакция возвращает соединение в пул с открытой транзакцией.

## Features / targets

`default = []`; подрайверные weak-форварды (`sqlite/postgres-storage-{nativetls,
rustls}`, `redis-storage`, `turso-storage`), legacy-алиас `sqlx` (два драйвера),
`dialogue`, `atomic-dialogue-storage`, `cbor/bincode-serializer`,
`cloudflare-sqlite-storage` (только emscripten, вне его молча no-op — B7-D12).
In-memory бэкенд компилируется всегда.

## Дефекты

B7-D01…D15 — см. [досье кандидатов](../candidates.ru.md) и
[реестр дефектов](../defects.ru.md). Независимое ревью запущено.
