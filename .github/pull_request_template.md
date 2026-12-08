<!-- English or Russian is welcome / Можно заполнить по-русски или по-английски. -->
## Scope / Объём работ

- Task or issue / Задача:
- Base SHA and head SHA / Ревизии:
- What changed and why / Что и зачем изменилось:
- Explicitly approved scope expansions (if any) / Согласованные расширения:
- Authoring mode / Авторство: human / agent-assisted production code / agent-implemented

## Contracts and cost / Контракты и ресурсы

- Public API, wire or persistence changes / Изменения контрактов:
- Changelog, migration, package/version impact / Changelog и миграция:
- Dependency and generated-file changes / Зависимости и codegen:
- Existing components reused; new infrastructure and authorization / Повторное использование и новые подсистемы:
- Multipart implications / Multipart:
- Performance evidence or justified N/A / Производительность:

## Historical compatibility / Историческая совместимость

| Affected crate / Крейт | Released tag and immutable SHA / Релиз | API diff, downstream, replay/fuzz status / Проверки |
|---|---|---|
| | | |

List material divergences, minimized reproducers, spec references, classifications and maintainer dispositions. An old bug may be fixed; unexplained differences block readiness. / Укажите расхождения, reproducer, спецификацию, классификацию и решение мейнтейнера. Старые баги можно исправлять; необъяснённые расхождения блокируют готовность.

## Lean / Формальная верификация

- [ ] Agent production-code contribution: relevant Lean evidence supplied on exact candidate / Агент предоставил необходимое доказательство.
- [ ] Human contribution: proof supplied, or maintainer proof work pending / Человек предоставил доказательство либо ожидается работа мейнтейнера.
- [ ] Non-semantic change: verification-impact disposition recorded / Семантика не изменена, влияние обосновано.

<!-- Select applicable item; unchecked human proof work is allowed at submission, not at merge. / Отметьте применимый пункт; отсутствие доказательства у человека допустимо при подаче, но не при merge. -->

- Source SHA, theorem/obligation names, proof boundary, axioms, extraction/check/strict build and exact-head CI evidence / Источники, теоремы, границы, аксиомы, проверки:

## Validation / Проверки

| Command or check / Команда | Exact SHA, config / Ревизия, конфигурация | PASS / FAIL / BLOCKED / SKIPPED / NOT RUN | Evidence / Доказательства |
|---|---|---|---|
| | | | |

- Known inherited failures and baseline reproducer / Унаследованные падения:
- Remaining risks and follow-ups / Риски и дальнейшая работа:

<!-- Passing CI is not merge authorization. / Зелёный CI не является разрешением на merge. -->

## Additional contract evidence / Дополнительные проверки контрактов

- Public entry-point or downstream test / Тест через публичный API:
- Feature-unification impact and supported configurations / Влияние объединения features:
- Observable effects, failure/cancellation boundaries, deterministic clock (if relevant) / Эффекты, сбои, отмена, часы:
- Package preflight (if affected), or reason not applicable / Проверка package или причина N/A:

<!-- Only complete applicable fields. Do not claim CI, model-checking or proof coverage beyond actual evidence. -->
