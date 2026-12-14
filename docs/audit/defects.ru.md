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
