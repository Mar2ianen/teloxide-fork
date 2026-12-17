# Архитектурный аудит: что перенесено в next

[English version](README.md)

[Исходный аудит workspace (#778)](https://github.com/Mar2ianen/teloxide-fork/pull/778)
проводился на `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58`. Здесь сверены отдельные
результаты с `next@73c261a9` для 0.21. Инвентарь исходного аудита описывает
свой снимок, а не текущую готовность к релизу. Строки ниже подтверждают
отдельные изменения, а не перенос PR целиком.

## Уже в next

| Область | Что перенесено | Подтверждение |
| --- | --- | --- |
| Polling и dispatcher | Polling владеет watermark и поколениями токена остановки; dispatcher сохраняет буфер обновлений при завершении воркера. | [Polling](https://github.com/Mar2ianen/teloxide-fork/commit/384b0d8b), [dispatcher](https://github.com/Mar2ianen/teloxide-fork/commit/d24920bf) |
| Планировщик исходящих запросов | Регрессионный тест проверяет, что пересборка лимитов сохраняет учёт запросов в работе. | [Тест](https://github.com/Mar2ianen/teloxide-fork/commit/497cc585) |
| Storage V2 | SQLite, PostgreSQL и Turso сохраняют монотонность fencing-токенов при откате. При переходе на upstream Turso сохранена тестовая база 0.8.4. | [SQLite/PostgreSQL #848](https://github.com/Mar2ianen/teloxide-fork/pull/848), [Turso #849](https://github.com/Mar2ianen/teloxide-fork/pull/849), [обновление #850](https://github.com/Mar2ianen/teloxide-fork/pull/850) |
| Старые хранилища диалогов | PostgreSQL и Redis отличают ошибки декодирования от других ошибок чтения. Это классификация, не новое условное восстановление. | [Классификация](https://github.com/Mar2ianen/teloxide-fork/commit/a2e3bc7f) |
| Formal | Независимый Lean-оракул проверяет Rust `Scope::new` на описанном домене. Точка входа для экстракции компилирует тот же Rust-предикат; это ещё не доказательство соответствия и не оракул для `ScopedKey`. | [Границы оракула](../../verification/storage/README.md) · [#859](https://github.com/Mar2ianen/teloxide-fork/pull/859) |
| Multipart-загрузки | Ошибка открытия файла возвращается до отправки HTTP. Обработка ошибок после начала streaming не изменилась. | [#858](https://github.com/Mar2ianen/teloxide-fork/pull/858) |
| Ротация OAuth | Ошибка хранилища при отзыве предыдущего токена останавливает выдачу новой пары. | [#857](https://github.com/Mar2ianen/teloxide-fork/pull/857) |
| Неизвестные сущности | Архив сохраняет тег, поля и UTF-16-диапазон; типизированные JSON- и multipart-запросы отклоняют такие сущности до отправки. | [#860](https://github.com/Mar2ianen/teloxide-fork/pull/860) |

## Что не закрыто влитыми изменениями

- [#778](https://github.com/Mar2ianen/teloxide-fork/pull/778) и
  [#792](https://github.com/Mar2ianen/teloxide-fork/pull/792): сверять каждый
  оставшийся инвариант с текущим кодом; исходные пачки целиком не вливать.
- [#91](https://github.com/Mar2ianen/teloxide-fork/pull/91) и
  [#312](https://github.com/Mar2ianen/teloxide-fork/pull/312): декодирование вложенного
  Rich в Inline отдельно от уже влитого самостоятельного Rich. Тест конкретного
  Article в #859 не чинит общий `Deserialize`; нужна совместимость JSON, RON и CBOR.
- [#653](https://github.com/Mar2ianen/teloxide-fork/pull/653) и
  [#734](https://github.com/Mar2ianen/teloxide-fork/pull/734): тест обычной цепочки
  из трёх сообщений в Workerd (#859) не обосновывает общий лимит native/WASM.
- [#627](https://github.com/Mar2ianen/teloxide-fork/pull/627): не путать
  дифференциальные тесты с доказательством, связанным с реализацией на Rust.

Правила совместимости описаны в [решениях по API 0.21](../releases/0.21-api-decisions.md),
требования к проверкам — в [руководстве по тестированию](../development/testing.md).
Эта сводка не означает, что релиз готов.
