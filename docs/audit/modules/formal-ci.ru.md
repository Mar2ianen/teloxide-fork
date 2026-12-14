# Формальная верификация, CI и тестовая инфраструктура

Evidence: отчёт батча [B9](../batches/B9-formal-ci-tests.md) на коммите
`00e24f93`. Сам Lean-гейт в этом аудите **NOT RUN**; числа ниже — утверждения
lockfile/манифестов, сверенные на внутреннюю согласованность и выборочно
верифицированные координатором (grep `sorry`, объявления аксиом, права
workflows).

## Архитектура

```mermaid
flowchart LR
    P[Production Rust helpers] -->|git symlinks, 27 файлов| X[Aeneas/Charon extraction<br/>lean-rust 0.5.0]
    X --> M[Generated Lean models<br/>LeanRustGen/Model]
    S[Independent Spec/*.lean] --> Pr[Proofs/*.lean<br/>refinement obligations]
    M --> Pr
    Pr --> A[AxiomAudit: #print axioms<br/>134 theorems]
    O[Executable oracle Spec.Utf16] -->|differential test| P
```

- `verification/utf16/lean` — симлинк на `crates/teloxide-core/lean`
  (Lean `v4.35.0`, rev Aeneas запинен в `lakefile.toml`); 27 файлов
  `verification/utf16/src/*.rs` — git-симлинки (mode `120000`) на production
  модули, перепроверяемые в CI. SHA-256 хэши по элементам в
  `verification/utf16/lean-rust.lock` роняют любую production-правку без
  переэкстракции на проверке staleness.
- 41 обязательство `#[lean_rust::model]`, все `proved` в lockfile; 134
  аудируемых публичных теоремы зависят только от стандартных аксиом Lean
  (`Classical.choice`, `Quot.sound`, `propext`) или их подмножеств. `sorry`
  в Lean-исходниках: **0** (grep координатора). 2 сгенерированные аксиомы в
  `External.lean` (`core.result.Result.ok`, `core.slice.Slice.binary_search_by_key`)
  не входят ни в одну зависимость аудируемых теорем.
- Границы refinement заявлены в дереве и должны цитироваться, а не
  раздуваться: Serde-парсинг, построение таблицы границ из `str::chars`,
  HTTP/multipart, async/Tokio-шедулинг и атомарность storage — **вне**
  доказательств (assumed или тестируются отдельно). Ряд обязательств
  доказывает лишь равенство констант (B9-D13).

## Контракты и инварианты

- *Детект drift, не полноты*: гейт ловит изменения 27 моделированных хелперов,
  но не отсутствие модели для новой семантики (B9-D01, high). Называть workflow
  «enforcing правила Lean из AGENTS.md» неточно, пока нет проверки proof-impact.
- Граница доверия CI: все 10 workflows используют `permissions: contents: read`,
  SHA-pinned actions, `persist-credentials: false`, нет `secrets.*`, нет
  `pull_request_target`. Lake-кэш сохраняется только при зелёных push в `next`.
- `ci-pass` включает только `fmt`+`test`+`check-examples` (`ci.yml:49-52`);
  формальный гейт — отдельная проверка (B9-D02).

## Тесты

67 интеграционных файлов, ~1 500 unit-тестов, 8 блоков `proptest!`,
5 fuzz-targets (бюджеты CI 20–60 c), 3 бенча (bench-job в CI нет). Живых
Telegram-тестов и тестов с секретами в CI нет. Тесты Postgres/Redis локально
молча `#[ignore]` без cfg `CI_POSTGRES`/`CI_REDIS` (B9-D11).

## Дефекты

B9-D01…D13 — см. [реестр дефектов](../defects.ru.md). Главные: D01 (полнота
формального гейта), D02 (scope `ci-pass`), D08 (хардкод списка модулей
axiom-аудита).
