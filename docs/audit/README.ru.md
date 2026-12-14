# Teloxide Fork — документация архитектурного аудита

Двуязычная (EN/RU) документация аудита всего workspace. Русские версии лежат
рядом с английскими с суффиксом `.ru.md` и семантически эквивалентны.

Базовый коммит: `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58` (ветка
`docs/architecture-audit-ru-en`, worktree `teloxide-audit-wt`). Основной
checkout содержит постороннюю незакоммиченную работу и аудитом не
затрагивается; при смене базы инвентарь перегенерируется.

## Индекс

| Документ | EN | RU |
|---|---|---|
| Реестр покрытия аудита (привязка к коммиту) | [registry.md](registry.md) | [registry.ru.md](registry.ru.md) |
| Архитектура workspace и карта зависимостей | [architecture.md](architecture.md) | [architecture.ru.md](architecture.ru.md) |
| Инвентарь модулей (сгенерирован, 713 файлов) | [inventory.md](inventory.md) | — (сгенерирован) |
| Каталог глобальных инвариантов | [invariants.md](invariants.md) | [invariants.ru.md](invariants.ru.md) |
| Матрица совместимости features/targets | [feature-target-matrix.md](feature-target-matrix.md) | [feature-target-matrix.ru.md](feature-target-matrix.ru.md) |
| Реестр дефектов | [defects.md](defects.md) | [defects.ru.md](defects.ru.md) |
| Индекс ADR | [adr/README.md](adr/README.md) | [adr/README.md](adr/README.md) |
| Отчёты батчей аудита (evidence) | `batches/B1…B9` | — (evidence, EN) |
| Документация по подсистемам | `modules/` | `modules/*.ru.md` |

Метод: девять read-only батчей аудита (B1–B9) с непересекающимися областями
работают параллельно; координатор перепроверяет утверждения батчей по коду и
фиксирует дефекты только с evidence `file:line`. Исправления production-кода
следуют правилу Lean-верификации репозитория (корневой `AGENTS.md`): ни одно
исправление не вносится без формального доказательства или явно
зафиксированного решения мейнтейнера. Единица прогресса — *проверенный
модуль*, а не количество файлов или строк.
