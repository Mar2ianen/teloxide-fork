# Каталог глобальных инвариантов

Для каждого инварианта указана точка enforcement. Статусы: `verified`
(прочитано в коде координатором или батчем с перепроверкой), `pending`
(ожидаются детали B1–B9).

| # | Инвариант | Enforcement | Статус |
|---|---|---|---|
| G1 | Нет `unsafe` в крейтах `teloxide-core` / `teloxide` | `#![forbid(unsafe_code)]` в core lib.rs:79, teloxide lib.rs:129 | verified |
| G2 | Core не зависит обратно от framework (dispatcher/dialogue/macros) | ownership в AGENTS.md core; граф крейтов в architecture.md | verified (уровень манифестов) |
| G3 | Вход кодогенерации — канонический JSON IR `codegen/bot_api_ir.json`; `schema.ron` удалён | AGENTS.md core; B4 проверяет дерево | pending B4 |
| G4 | MSRV = rust-version 1.94 (workspace.package) | корневой Cargo.toml | verified |
| G5 | Официальная документация Telegram Bot API 10.5 авторитетнее локальных схем | корневой AGENTS.md; заголовки lib.rs | verified (политика) |
| G6 | `teloxide` реэкспортирует `teloxide_core::*` без затенения | teloxide lib.rs:157 | verified |
| G7 | Лимиты ресурсов enforced до материализации (очереди/ретраи/рекурсия ограничены) | политика; evidence по местам ожидается | pending B3/B5/B6 |
| G8 | Оффсеты сущностей сообщений — в UTF-16 code units | B1 (message_entity) + Lean differential tests | pending B1/B9 |
| G9 | Атомарность CAS в Storage V2 по каждому бэкенду | матрица B7 | pending B7 |
| G10 | Доказательства Lean привязаны к исходникам (Aeneas); `sorry`/неодобренные аксиомы не evidence | Статический аудит B9 + grep координатора: `sorry` = 0 в Lean-дереве; 2 сгенерированные аксиомы в `External.lean` не входят ни в одну зависимость; 41/41 proved, 134 теоремы только на стандартных аксиомах. Перезапуск гейта в этом аудите NOT RUN | verified (static); запуск гейта pending |
| G11 | Владение multipart-вложениями прослеживается end-to-end | B2/B4 | pending |
| G12 | Секреты не попадают в логи/фикстуры; PR-код не получает production credentials | B9: все 10 workflows `contents: read`, SHA-pinned actions, нет `pull_request_target` и секретов (grep координатора подтвердил набор workflows и отсутствие pull_request_target) | verified (static) |
