# Архитектурный аудит: что перенесено в next

[English version](README.md)

[Исходный аудит workspace (#778)](https://github.com/Mar2ianen/teloxide-fork/pull/778)
проводился на `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58`. Здесь сверены отдельные
результаты с `next@2c49b0a3` для 0.21. Инвентарь исходного аудита описывает
свой снимок, а не текущую готовность к релизу. Строки ниже подтверждают
отдельные изменения, а не перенос PR целиком.

## Уже в next

| Область | Что перенесено | Подтверждение |
| --- | --- | --- |
| Polling и dispatcher | Polling владеет watermark и поколениями токена остановки; dispatcher сохраняет буфер обновлений при завершении воркера. | [Polling](https://github.com/Mar2ianen/teloxide-fork/commit/384b0d8b), [dispatcher](https://github.com/Mar2ianen/teloxide-fork/commit/d24920bf) |
| Планировщик исходящих запросов | Регрессионный тест проверяет, что пересборка лимитов сохраняет учёт запросов в работе. | [Тест](https://github.com/Mar2ianen/teloxide-fork/commit/497cc585) |
| Storage V2 | SQLite, PostgreSQL и Turso сохраняют монотонность fencing-токенов при откате. При переходе на upstream Turso сохранена тестовая база 0.8.4. | [SQLite/PostgreSQL #848](https://github.com/Mar2ianen/teloxide-fork/pull/848), [Turso #849](https://github.com/Mar2ianen/teloxide-fork/pull/849), [обновление #850](https://github.com/Mar2ianen/teloxide-fork/pull/850) |
| Старые хранилища диалогов | PostgreSQL и Redis отличают ошибки декодирования от других ошибок чтения. Это классификация, не новое условное восстановление. | [Классификация](https://github.com/Mar2ianen/teloxide-fork/commit/a2e3bc7f) |
| Formal | Lean доказал соответствие извлечённого байтового предиката Scope спецификации. Исполняемый оракул проверяет оба конструктора и сверяет допустимость ScopedKey с независимой моделью Lean, но не доказывает соответствие. | [Oracle](../../verification/storage/README.md) · [#874](https://github.com/Mar2ianen/teloxide-fork/pull/874), [#881](https://github.com/Mar2ianen/teloxide-fork/pull/881) |
| Multipart-загрузки | Ошибка открытия файла возвращается до отправки HTTP. Обработка ошибок после начала streaming не изменилась. | [#858](https://github.com/Mar2ianen/teloxide-fork/pull/858) |
| Ротация OAuth | Ошибка хранилища при отзыве предыдущего токена останавливает выдачу новой пары. | [#857](https://github.com/Mar2ianen/teloxide-fork/pull/857) |
| Неизвестные сущности | Архив сохраняет тег, поля и UTF-16-диапазон; типизированные JSON- и multipart-запросы отклоняют такие сущности до отправки. | [#860](https://github.com/Mar2ianen/teloxide-fork/pull/860) |
| Восстановление диалогов | При инициализации отсутствующей записи PostgreSQL и Redis сохраняют значение, записанное параллельно. Существующую нечитаемую запись не перезаписывают. | [#861](https://github.com/Mar2ianen/teloxide-fork/pull/861) |
| Ротация OAuth | Индекс семейства больше не хранит ссылки на уже использованные токены; записи для проверки повторного использования сохраняются. | [#862](https://github.com/Mar2ianen/teloxide-fork/pull/862) |
| Inline Rich | Декодирование вариантов с тегом поддерживает HTML/Markdown, шесть видов медиа по ссылке, скалярные блоки, цитаты, галереи с подписями, списки, таблицы, медиа по ссылке, типизированные кнопки и числовой текст. | [#867](https://github.com/Mar2ianen/teloxide-fork/pull/867), [#868](https://github.com/Mar2ianen/teloxide-fork/pull/868), [#869](https://github.com/Mar2ianen/teloxide-fork/pull/869), [#870](https://github.com/Mar2ianen/teloxide-fork/pull/870), [#871](https://github.com/Mar2ianen/teloxide-fork/pull/871), [#875–#880](https://github.com/Mar2ianen/teloxide-fork/compare/4f47ba0c...f9750fd6) |
| Жизненный цикл сообщений | Обычная цепочка ответа на закрепление проверена нативно и в Workerd. Обход упомянутых пользователей больше не рекурсивный. | [#866](https://github.com/Mar2ianen/teloxide-fork/pull/866), [#868](https://github.com/Mar2ianen/teloxide-fork/pull/868) |
| Редактирование ephemeral-текста | JSON-запрос отклоняет локальный файл до HTTP; File ID, URL и multipart-редактирование медиа не изменились. | [#872](https://github.com/Mar2ianen/teloxide-fork/pull/872) |
| Формат вариантов опроса | Ошибка известного поля форматирования больше не скрывается. Валидные JSON, RON и CBOR и исходящая сериализация не меняются. | [#873](https://github.com/Mar2ianen/teloxide-fork/pull/873) |
| Dispatcher | Подписки веток сверены с достижимостью при исполнении. Подробная трассировка не выводит известные тела запросов с учётными данными. | [#882](https://github.com/Mar2ianen/teloxide-fork/pull/882), [#883](https://github.com/Mar2ianen/teloxide-fork/pull/883) |

## Что осталось

- [#778](https://github.com/Mar2ianen/teloxide-fork/pull/778) и
  [#792](https://github.com/Mar2ianen/teloxide-fork/pull/792): оставшиеся нужные
  совместимые исправления переносим отдельно. Для публичных результатов
  модерации нужно отдельное решение. Фиксированный лимит тела ответа и
  строгая проверка UTF-8 меняют контракт HTTP-клиента; черновик не
  подтверждает совместимость с существующими ответами локального Bot API.
- [#91](https://github.com/Mar2ianen/teloxide-fork/pull/91) и
  [#312](https://github.com/Mar2ianen/teloxide-fork/pull/312): координатные блоки
  и другие неподдержанные формы с тегом не входят в перечисленное подмножество
  Rich. Сериализация исходящих запросов от этого остатка не зависит.
- [#653](https://github.com/Mar2ianen/teloxide-fork/pull/653) и
  [#734](https://github.com/Mar2ianen/teloxide-fork/pull/734): нативные тесты и
  сценарии Workerd не устанавливают общий лимит для декодирования,
  клонирования, сериализации и освобождения всех рекурсивных вариантов.
- [#627](https://github.com/Mar2ianen/teloxide-fork/pull/627):
  закрыт без слияния. Доказательство #874 не охватывает строковую обёртку
  и ScopedKey. #881
  сверяет допустимость ScopedKey с независимым оракулом Lean; это не
  доказательство соответствия извлечённого кода.
- [#818](https://github.com/Mar2ianen/teloxide-fork/pull/818) запланирован для
  0.21.1 и не входит в эту сверку 0.21.

Правила совместимости описаны в [решениях по API 0.21](../releases/0.21-api-decisions.md),
требования к проверкам — в [руководстве по тестированию](../development/testing.md).
Эта сводка не означает, что релиз готов.
