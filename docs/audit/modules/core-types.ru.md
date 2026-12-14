# Типы teloxide-core — объектная модель Bot API

Evidence: батч [B1](../batches/B1-core-types.md) (прочитано 237 файлов; батч
прогнал `cargo test -p teloxide-core --lib -- types::` → 405 passed,
1 ignored). Координатор перепроверил ключевые пробы на `60ef6e74` (29 файлов
tagged enum, Unknown в 4; `tme_url` unwrap присутствует). Независимое ревью
запущено.

## Архитектура

- 464 структуры / 82 enum зеркалят граф объектов Bot API 10.5. Большинство
  типов выводится кодогенерацией из канонического JSON IR
  (`codegen/bot_api_ir.json`); политики (UTF-16 offsets, wire dispatch,
  unique-key JSON) написаны вручную.
- Сериализация: derived serde с `skip_serializing_none`; ручной dispatch
  (`MessageKind`/`UpdateKind`/`MediaKind`) буферизует через `UniqueJsonValue`
  (отклоняет дубли ключей), затем `serde_json::from_value`.
- UTF-16 entity offsets обработаны корректно (парсеры с границами скаляров,
  checked/lossy варианты, oracle + property тесты; Lean-доказано при
  предусловии `strictlyIncreasing` — см. [formal-ci.ru.md](formal-ci.ru.md)).

```mermaid
flowchart LR
    IR[bot_api_ir.json] --> CG[codegen tests]
    CG --> T[types/** structs+enums]
    W[wire JSON] --> UQ[UniqueJsonValue dispatch]
    UQ --> MK[MessageKind]
    UQ --> UK[UpdateKind]
    UK -->|unknown tag| ER[Error(Value) preserved]
    T --> S[serde out]
```

## Ключевые контракты и пробелы

- Обработка unknown-данных имеет четыре несогласованных уровня (B1-D01…D03):
  только у `MessageEntityKind` есть fallback `#[serde(other)]` из 35 tagged
  enum; unknown-поля derived-структуры теряют; отклонение дубликатов ключей
  зависит от пути.
- Числовые диапазоны: строго для `Percentage`/`Rgb`, только документация для
  остальных (B1-D04) — противоположные режимы отказа для входящих данных.
- Shared-reader путь `InputFile` буферизует без лимита (B1-D09 = корень
  B4-D02); attach-id нестабилен между pre-init клонами (B1-D10, ср. B4-D03).

## Дефекты

B1-D01…D23 — см. [реестр дефектов](../defects.ru.md); досье дописываются в
`candidates.ru.md`. `unsafe` в области нет.
