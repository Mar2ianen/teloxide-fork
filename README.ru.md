# Telorite

**Фреймворк для Telegram-ботов на Rust, основанный на [Teloxide](https://github.com/teloxide/teloxide).**

Начни с одного асинхронного обработчика. Когда бот вырастет, добавляй
типизированную маршрутизацию, хранение состояния и общую очередь отправки,
не переписывая приём обновлений и отправку ответов.

[Быстрый старт](#быстрый-старт) · [Руководство](https://github.com/Telorite/telorite/blob/next/docs/BOT_GUIDE.md) · [Примеры](https://github.com/Telorite/telorite/tree/next/crates/teloxide/examples) · [Аудит Bot API 10.5](https://github.com/Telorite/telorite/blob/next/docs/bot-api-10.5/README.md) · [English](https://github.com/Telorite/telorite/blob/next/README.md)

## Быстрый старт

Создай бота через [@BotFather](https://t.me/BotFather) и проект через
`cargo new my_bot`. Понадобится Rust **1.94 или новее**. Добавь зависимости:

```toml
[dependencies]
telorite = { git = "https://github.com/Telorite/telorite", rev = "29b84d89cd8d0c849ea67b2442951132d20329ce" }
tokio = { version = "1.39", features = ["macros", "rt-multi-thread"] }
```

Сохрани этот код в `src/main.rs`. Напиши боту, и он бросит кубик в ответ.

```rust,no_run
use telorite::prelude::*;

#[tokio::main]
async fn main() {
    telorite::repl(Bot::from_env(), |bot: Bot, msg: Message| async move {
        bot.send_dice(msg.chat.id).await?;
        Ok(())
    })
    .await;
}
```

Задай `TELOXIDE_TOKEN` в окружении и запусти `cargo run`. Не добавляй токен
в Git. В [руководстве](https://github.com/Telorite/telorite/blob/next/docs/BOT_GUIDE.md#getting-started) есть команды настройки для Linux,
macOS и Windows.

Зависимость закреплена на неизменяемой ревизии Git, а не на версии с crates.io.
Пакет `teloxide` в реестре относится к исходному проекту.

## Что можно собрать

- **Telegram Bot API 10.5.** Типизированные запросы и обновления. Поддержанные возможности и расхождения описаны в [аудите API](https://github.com/Telorite/telorite/blob/next/docs/bot-api-10.5/README.md).
- **Маршрутизация обновлений.** Long polling или webhooks, обработчики на [dptree](https://github.com/Telorite/telorite/blob/next/DPTREE_GUIDE.md) и [типизированные команды](https://github.com/Telorite/telorite/blob/next/docs/BOT_GUIDE.md#commands) с feature `macros`.
- **Управляемая очередь отправки.** [`OutboundQueue`](https://github.com/Telorite/telorite/blob/next/docs/OUTBOUND_SCHEDULER.md) позволяет делить лимиты между отправителями. Обычные запросы `Bot` не используют её автоматически.
- **Форматирование и черновики.** [Обработка HTML и Markdown](https://github.com/Telorite/telorite/blob/next/docs/RICH_TEXT.md) и [асинхронная отправка черновиков](https://github.com/Telorite/telorite/blob/next/docs/BOT_GUIDE.md#optional-runtime-features) включаются отдельно.

### Состояние и диалоги

[Хранилище диалогов](https://github.com/Telorite/telorite/blob/next/docs/BOT_GUIDE.md#dialogues-management) сохраняет состояние
разговора между обновлениями. [Storage V2](https://github.com/Telorite/telorite/tree/next/crates/teloxide-storage)
предоставляет отдельный KV API с пространствами ключей, условной записью
и арендами. [Крейт статистики](https://github.com/Telorite/telorite/tree/next/crates/teloxide-statistics)
в линейке 0.21 остаётся экспериментальным.

## Платформы и релизы

**Linux — Tier 1.** macOS, Windows, FreeBSD и WASM — Tier 2, с
[отдельными проверками перед релизом](https://github.com/Telorite/telorite/blob/next/docs/development/release.md#required-release-platform-checks).
[Эксперимент Workers](https://github.com/Telorite/telorite/tree/next/experiments/cloudflare-tokio)
проверяет отдельные сценарии в Workerd. У обычного WASM свой набор проверок;
ни тот, ни другой не подтверждают полный паритет с нативным Dispatcher.

[Релизы](https://github.com/Telorite/telorite/releases) · [Миграция](https://github.com/Telorite/telorite/blob/next/MIGRATION_GUIDE.md) · [Имена пакетов и алиасы](https://github.com/Telorite/telorite/blob/next/docs/releases/telorite-packaging.md)

## Сообщество

В основе Telorite — работа проекта [Teloxide](https://github.com/teloxide/teloxide)
и его контрибьюторов. Принимаем вклады на русском и английском.

[Как внести вклад](https://github.com/Telorite/telorite/blob/next/CONTRIBUTING.ru.md) · [Поддержка](https://github.com/Telorite/telorite/blob/next/SUPPORT.ru.md) · [Безопасность](https://github.com/Telorite/telorite/security/policy) · [MIT](https://github.com/Telorite/telorite/blob/next/LICENSE)
