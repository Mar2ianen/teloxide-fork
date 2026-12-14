# Реестр покрытия аудита

Привязка к коммиту `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58`, перебазировано на
`60ef6e74` (tip origin/next на момент ребейза). Ветка
`docs/architecture-audit-ru-en` запушена 14.12.2026; **draft PR #778**
(https://github.com/Mar2ianen/teloxide-fork/pull/778) → база `next`.
Статусы:
`pending` → `audit_running` → `audited` (отчёт батча записан) → `reviewed`
(выборочная перепроверка координатором + независимый ревьюер) →
`documented` (RU/EN документация модулей написана) → `verified` (гейты
пройдены). Строка становится `verified` только при наличии evidence в файле
батча.

| Батч | Область | Файлов | Строк | Статус | Evidence |
|---|---|---:|---:|---|---|
| B1 | teloxide-core `types/**`, `types.rs` | 238 | ~101k по крейту | audited + независимое ревью на 60ef6e74 (18 confirmed, 5 corrected, включая D06 исправлен/D20 частично; новые B1R-01…04 живы; тесты ревьюера 426 passed) | batches/B1-core-types.md, B1-review.md |
| B2 | teloxide-core `payloads/**`, `requests/**`, `adaptors/**` | ~230 | — | audited + независимое ревью на 60ef6e74 (8 confirmed, 6 corrected, 0 refuted; раскол B2-D01 подтверждён, фикс bbe767ac вне предков базы; новые B2R-01 high, B2R-02/03; тесты ревьюера PASS) | batches/B2-core-payloads-requests.md, B2-review.md |
| B3 | teloxide-core `net/**`, `bot/**`, `outbound/**`, `errors.rs`, `util.rs` | ~15 | 19 774 | audited + независимое ревью (D01/D02/D05/D07 confirmed с эмпирикой; D06 скорректирован в low; новые B3R-01…03) | batches/B3-core-net-bot-outbound.md, B3-review.md |
| B4 | teloxide-core `codegen/**`, `serde_multipart/**`, `local_macros.rs`, `self_check.rs` | ~17 | — | audited + независимое ревью на 60ef6e74 (0 опровергнутых; D10/D11 скорректированы; extended D05/D09/D12/D14; новые B4R-01…06, включая CRLF-инъекцию в заголовок; тесты ревьюера PASS) | batches/B4-core-codegen-multipart.md, B4-review.md |
| B5 | teloxide `dispatching/**`, `stop.rs`, `backoff.rs`, `error_handlers.rs` | ~10 | — | audited + независимое ревью на 60ef6e74 (13 confirmed, 4 corrected, D08 опровергнут-исправлен; новые B5R-01…05; тесты ревьюера PASS) | batches/B5-teloxide-dispatching.md, B5-review.md |
| B6 | teloxide `update_listeners/**`, `repls/**`, `sugar/**`, `utils/**`, `drafter/**` | ~25 | — | audited + независимое ревью на 60ef6e74 (D01 confirmed, унаследован из upstream; D05 опровергнут-исправлен #766; D08 confirmed+расширен; **новый B6R-01 high: двойная доставка polling, воспроизведено пробой**; B6R-02…06) | batches/B6-teloxide-listeners-utils.md, B6-review.md |
| B7 | teloxide-storage (весь крейт) | 17 | 7291 | audited + независимое ревью на 60ef6e74 (7 confirmed +2 extended, 3 corrected, D05 механизм скорректирован, D04 опровергнут-исправлен; новые B7R-01…06) | batches/B7-teloxide-storage.md, B7-review.md |
| B8 | teloxide-auth, teloxide-macros, teloxide-moderation, teloxide-renderer, teloxide-statistics | ~41 | 12 303 | audited + независимое ревью на 60ef6e74 (34 confirmed, 9 corrected, включая macros в основном исправлены ребазой, renderer паника исправлена/мусор остался; новые B8R-01…06; тесты ревьюера PASS по всем крейтам) | batches/B8-small-crates.md, B8-review.md |
| B9 | Lean/formal, CI, матрица features, тесты, fuzz, бенчмарки | — | — | audited + независимое ревью (11 confirmed, 2 corrected: D04, D05→low; 8 новых B9R-01…08; Lean-гейт NOT RUN) | batches/B9-formal-ci-tests.md, B9-review.md |

## Инвентарь (проверено скриптом на этом коммите)

Сгенерировано `scripts/audit_gen_inventory.py` → [inventory.md](inventory.md):
713 файлов `.rs`, 152 484 строки. По крейтам: teloxide 120 файлов/31 782
строки (включая примеры), teloxide-core 536/101 108, teloxide-storage
17/7 291, teloxide-auth 8/5 141, teloxide-moderation 1/2 199,
teloxide-renderer 14/1 787, teloxide-statistics 6/1 748, teloxide-macros
11/1 428.

## Журнал workspace-верификации

| Проверка | Команда | Результат |
|---|---|---|
| Генерация инвентаря | `python3 scripts/audit_gen_inventory.py .` | PASS (713 файлов) |
| rustdoc | `cargo +nightly doc` / cfg docsrs | NOT RUN |
| fmt | `cargo fmt --all -- --check` | PASS (чистый HEAD worktree, 14.12.2026) |
| clippy | `cargo clippy --workspace --all-targets --all-features` | PASS на `60ef6e74` (14.12.2026, предупреждений нет; форма `-D warnings` NOT RUN, но предупреждений не было) |
| rustdoc | `cargo doc --workspace --no-deps` | PASS-WITH-WARNINGS на `60ef6e74`: 6 битых intra-doc ссылок (SqliteStorage×3, RedisStorage, webhooks×2) — предсуществующие (DOC-02) |
| тесты | `cargo test --workspace` | **PASS полный прогон на `60ef6e74` (14.12.2026): 1244 passed, 0 failed, exit 0** (TMPDIR=target/tmp) |
| Lean formal gate | по docs/development/verification.md (pinned Nix flake `conao3/lean-leanfran/f916ea9…`, инструмент `lean-rs-0.5.0`) | **PASS локальная полная последовательность на `60ef6e74` (14.12.2026)**: extract → check → normalize → obligations (45/45) → source-link → `LEAN_RUST_REQUIRE=proved cargo build --locked` → axiom audit PASS (153 публичных теоремы, только стандартные аксиомы; сгенерированные аксиомы External не входят ни в одну зависимость). Дерево чисто после normalize. Две ранние попытки BLOCKED локальной disk quota при `nix develop`. CI-job `formal-and-executable-oracle` в PR #778 — авторитетный для merge прогон |
