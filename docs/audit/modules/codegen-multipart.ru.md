# Пайплайн кодогенерации и multipart-сериализация

Evidence: батч [B4](../batches/B4-core-codegen-multipart.md) (батч PASS:
codegen 26, serde_multipart 26, schema_check 19, self_check 6 тестов,
check-only режим, дерево не изменено).

## Пайплайн

```mermaid
flowchart LR
    H[Frozen Bot API 10.5 HTML<br/>SHA-256 pinned] --> DOM[tools/bot-api-dom]
    DOM --> IR[bot_api_ir.json<br/>194 methods, 426 objects]
    IR --> SO[schema_from_ir + schema_overrides.json]
    SO --> G[#[test] generators<br/>payloads/requester/forward/types-check]
    G -->|rustfmt subprocess| OUT[checked-in generated files]
    OUT -->|ensure_files_contents| CHK{stale?}
```

- Генерация test-driven: весь модуль `codegen` — `#[cfg(test)]`; генераторы
  рендерят текст, гоняют внешний `rustfmt` (`$RUSTFMT`) и сравнивают с
  checked-in файлами. По умолчанию check-only; `TELOXIDE_CODEGEN_WRITE`
  (по presence — B4-D08) включает write mode.
- `serde_multipart` сериализует payload в form parts; вложения собираются
  ручной/макросной траверсалью (`MultipartPayload`) в порядке payload после
  инициализации attach id при сериализации.

## Инварианты и пробелы

- Wire-инвариант (runbook): ровно одна form part на `attach://` id —
  нарушается для post-init клонов (B4-D03, запинено тестом) и нигде не
  проверяется в runtime (B4-D04).
- Нет лимитов размера/количества до материализации (B4-D02; тот же корень,
  что B1-D09).
- Слепые зоны schema-check запинены как проходящие тесты (B4-D05):
  string-enum loss, integer ranges, bool requiredness, union membership не
  проверяются.
- `self_check` — read-only runtime-сверка (`getMe`/`getWebhookInfo` с
  объявленными ожиданиями), а не codegen-проверка.

## Дефекты

B4-D01…D15 — см. [реестр дефектов](../defects.ru.md). Ревью запущено.
