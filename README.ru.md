# Teloxide — форк

[English](README.md) · **Русский**

[Teloxide](https://github.com/teloxide/teloxide) — фреймворк для разработки Telegram-ботов на Rust. Этот репозиторий — форк Telorite, нацеленный на актуальную поддержку Telegram Bot API, совместимость и качество реализации.

## Возможности

- Типизированный Telegram Bot API, long polling, webhooks и управляемое завершение работы.
- Декларативная маршрутизация обновлений на основе `dptree`, команды и диалоги.
- Независимо версионируемые крейты `teloxide`, `teloxide-core` и `teloxide-macros`.
- Дополнительные runtime-компоненты и возможности включаются явно через features.
- Проверка корректности UTF-16 offsets и других формализованных правил с использованием Lean/Aeneas; границы доказательств описаны в документации. Это не заявление о формальной верификации всей библиотеки.

[Telorite](https://github.com/Telorite) · [CI](https://github.com/Mar2ianen/teloxide-fork/actions/workflows/ci.yml) · [English](README.md) · [Покрытие Bot API 10.5](docs/bot-api-10.5/README.md) · [MIT](LICENSE)

[**Экспериментальный компонент: `teloxide-statistics`**](crates/teloxide-statistics/README.md).
В линейке 0.21 отдельный крейт статистики доступен для пробного использования.
Стабильность для продакшена не гарантируется; для интеграции закрепи проверенную ревизию.

## Имена пакетов форка

Для crates.io форк использует имена `telorite` и `telorite-*`, отдельно от
upstream-пакетов `teloxide`. Основной крейт импортируется как `telorite`.
Существующие импорты `teloxide::` можно сохранить через Cargo-алиас
`teloxide = { package = "telorite", version = "…" }`, подставив реально
опубликованную версию. У вспомогательных крейтов имена Rust-библиотек
сохранены. Переименование не означает публикацию.

## Быстрый старт

Полная инструкция по установке, примеры ботов, список features и дополнительные материалы находятся в [английском README](README.md). Используйте фактически выпущенный тег нужного крейта и его release notes. Версии форка и upstream не обязательно совпадают; наличие Git-тега не гарантирует публикацию на crates.io.

- [Релизы форка](https://github.com/Mar2ianen/teloxide-fork/releases)
- [История изменений](CHANGELOG.md)
- [Миграция](MIGRATION_GUIDE.md)
- [Руководство по dptree](DPTREE_GUIDE.md)
- [Rich text](docs/RICH_TEXT.md)
- [Outbound scheduler](docs/OUTBOUND_SCHEDULER.md)

## WebAssembly и Cloudflare Workers

Экспериментальная сборка для Cloudflare Workers (Emscripten/Tokio, локальный workerd в CI) и матрица совместимости целей/фич — в документах [Cloudflare Workers](docs/cloudflare-workers.md) и [на русском](docs/cloudflare-workers.ru.md); минимальный production-шаблон webhook-бота — в [`workers-starter/`](workers-starter/). Native defaults не меняются; production-поддержка Workers не заявляется.

## Вклад в проект

Принимаются вклады на русском и английском языках. От человека не требуется знание Lean для подачи PR: недостающие доказательства перед merge выполняет мейнтейнер. Для агентских изменений production-кода формальная верификация обязательна в самой задаче агента.

- [Правила для контрибьюторов](CONTRIBUTING.ru.md)
- [Инструкции для агентов](AGENTS.md)
- [Формальная верификация](docs/development/verification.md)
- [Историческая совместимость](docs/development/compatibility.md)
- [Поддержка](SUPPORT.ru.md)
- [Безопасность](SECURITY.ru.md)
- [Правила поведения](CODE_OF_CONDUCT.ru.md)

Это русскоязычная обзорная страница, а не полный перевод примеров и release-specific разделов английского README. Актуальные версии и полный API следует проверять по релизам и документации соответствующего крейта.

## Стабильность

[Политика стабильности и совместимости](STABILITY.ru.md) описывает независимое версионирование крейтов, изменения Telegram Bot API и разбор исторических расхождений.
