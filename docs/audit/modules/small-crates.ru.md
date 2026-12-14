# Малые крейты — auth, macros, moderation, renderer, statistics

Evidence: батч [B8](../batches/B8-small-crates.md) (прочитано 12 303 строки;
`cargo test --all-features --lib` PASS по всем пяти крейтам: auth 48,
macros 8, moderation 23, renderer 45, statistics 36; Python-тесты statistics
пропущены — нет sklearn). Дефекты renderer проверены батчем пробами (пробы
удалены). Независимое ревью запущено.

## teloxide-auth
Ядро OAuth authorization-server поверх Storage V2, верификация OIDC RS256 по
JWKS потребителя, Telegram identity, адаптеры axum/RMCP. Входы до
аутентификации должны ограничиваться до аллокаций (B8-D01); хэши семейства
токенов растут append-only с ценой ротации O(n²) (B8-D05); ошибки отзыва
глотаются (B8-D06).

## teloxide-macros
Семейство derive `BotCommands`. Финальный неймспейс команд после rename rules
никогда не валидируется (B8-D14); строки prefix/separator без проверок
(B8-D15); generated parse всегда аллоцирует owned args (B8-D18). Внутри
крейта всего 8 тестов.

## teloxide-moderation
Крейт из одного файла (2 199 строк): пайплайн модерации prepared-action.
Инварианты `TargetRef` не enforced (pub-варианты обходят валидацию,
исполнители берут сырой `i64` — B8-D20); окно отмены оставляет строки в
Processing без контракта восстановления (B8-D23).

## teloxide-renderer
Рендеринг HTML/MarkdownV2 + общий render IR. Экранирование — граница
безопасности: `html::link` не экранирует `"` в URL (B8-D28, high —
attribute breakout; TG HTML style требует entity-экранирования, `&quot;` —
поддерживаемая именованная сущность); breakout по label в markdown (B8-D29);
паники рендерера на враждебных сущностях (B8-D30). Правило TG MarkdownV2:
внутри code/pre экранируются только `` ` `` и `\` — IR экранирует избыточно
(B8-D32).

## teloxide-statistics
Чистые вычисления engagement/reputation/sentiment по умолчанию; опциональная
персистентность через Storage V2. Reputation loader не enforced
задокументированный whitelist фич (B8-D36); storage-hotspots имеют цену O(N²)
(B8-D42).

## Дефекты

B8-D01…D43 — см. [реестр дефектов](../defects.ru.md); досье пишутся в
`candidates.ru.md`. `unsafe` в области нет.
