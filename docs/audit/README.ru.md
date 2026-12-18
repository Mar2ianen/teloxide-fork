# Архитектурный аудит: что перенесено в next

[English version](README.md)

[Исходный аудит workspace (#778)](https://github.com/Mar2ianen/teloxide-fork/pull/778)
проводился на `00e24f9368979b7c1a6fbe8ef62916ee4bb45b58`. Здесь сверены отдельные
результаты с `next@a8d6172d` для 0.21. Инвентарь исходного аудита описывает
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

- [#778](https://github.com/Telorite/telorite/pull/778) и
  [#792](https://github.com/Telorite/telorite/pull/792) — исходные аудиты,
  а не единые релизные патчи. Помимо перечисленного выше:
  - B7R-04/05/06 (запуск схемы PostgreSQL, восстановление SQLite и
    классификация чтения Turso) [уже влиты](https://github.com/Telorite/telorite/commit/fe21519b).
    [#891](https://github.com/Telorite/telorite/pull/891) согласовал отчёты
    о возможностях встроенных реализаций Storage V2. Обработка ответов Redis V2
    (B7-D08) вошла в [#894](https://github.com/Telorite/telorite/pull/894)
    на `next@8a320888`. Реализация Redis совпадает с
    [#893](https://github.com/Telorite/telorite/pull/893), закрытым без слияния.
    Прежние адаптеры диалогов рассматриваются отдельно.
    Отказ при непредставимом TTL аренды [намеренный](https://github.com/Telorite/telorite/commit/71e87edd);
    не следует заменять его насыщением из черновика.
  - [#895](https://github.com/Telorite/telorite/pull/895) влит в `next@c496709c`.
    Он очищает ссылки на снятые резервы при обеих перестройках лимитов,
    сохраняя занятый лимит и возврат. В том же батче итеративный Clone для
    типизированных вложений Message, внутренний выбор маршрута и обычные
    сценарии Workerd. Общий предел не вводится, публичные типы не меняются,
    BC-021-24 не закрывается.
  - Дефолты форматирования описания опроса и экранирование кода Markdown
    [уже влиты](https://github.com/Telorite/telorite/commit/991275bc).
    Лог Dispatcher по умолчанию уже [не пишет тело апдейта](https://github.com/Telorite/telorite/commit/8c171014),
    а неверная настройка диалога уже [пишет в лог и пропускает апдейт](https://github.com/Telorite/telorite/commit/dad48f1f).
  - Новые результаты модерации, выбор первого multipart-вложения при дубле
    и запрет совпадающих команд нельзя переносить целиком: это меняет
    публичный результат или допустимые входы, в том числе покрытые
    [тестом алиасов](../../crates/teloxide/tests/bot_commands_alias.rs)
    и [тестом общего ID вложения](../../crates/teloxide-core/src/serde_multipart/integration_tests.rs).
    Для фиксированного лимита ответа, строгого UTF-8, принудительного
    завершения Dispatcher и реакции на панику пользовательского backoff
    нужны отдельные решения. Дополнительные события CI и аудит RustSec
    рассматриваются отдельно от действующей
    [проверки состава теорем Lean](https://github.com/Telorite/telorite/commit/619ba232).
- [#312](https://github.com/Telorite/telorite/pull/312) закрыт как заменённый
  без слияния; исходная ветка сохранена на `44d0358c`. Единственное
  самостоятельное изменение относительно ранней версии #91 касалось RON.
  Оно уже в `next`: общий разбор
  идентификаторов и строковых ключей, круговой тест отдельной структуры,
  вложенный Article с обоими порядками тега и отказ на дубле поля
  ([контракты](https://github.com/Telorite/telorite/commit/599ef100),
  [общий разбор ключей](https://github.com/Telorite/telorite/commit/a9cc6412),
  [тест на дубли](https://github.com/Telorite/telorite/commit/8e50e2e1)).
  Унаследованный общий диспетчер от этого не считается влитым.
- [#91](https://github.com/Telorite/telorite/pull/91) остаётся отдельной
  работой: перед заменой декодера нужна сверка общего диспетчера по
  форматам, порядкам ключей и режиму JSON `arbitrary_precision`.
  [#891](https://github.com/Telorite/telorite/pull/891) сохраняет форму Venue
  с данными провайдеров и проверяет путь Article.
  [#892](https://github.com/Telorite/telorite/pull/892) хранит матрицу всех
  делегатов в отдельном черновике. Обычный прогон зелёный, а локальный
  `arbitrary_precision` падает на полях с плавающей точкой корректного внешнего Location.
  Исправление nightly CI в #894 не меняет декодер и не переносит эту матрицу.
- [#653](https://github.com/Telorite/telorite/pull/653) (`806abbeb`):
  закрыт без слияния, исходная ветка сохранена. Фиксированный предел
  исключён из 0.21, а не реализован.
- [#734](https://github.com/Telorite/telorite/pull/734) (`b8be3aa2`):
  расширение стека при преобразовании уже есть
  ([b85f92ae](https://github.com/Telorite/telorite/commit/b85f92ae)),
  как и обычные сценарии native/Workerd. Расширение стека при каждом спуске
  общего JSON-парсера не влито и может рассматриваться отдельно. Старые
  тесты на размер стека не входят в релиз. #734 остаётся открытым
  для отдельной работы над общим JSON-парсером. Семантика Serde и рекурсивного Drop
  остаётся прежней. Общий предел и неограниченная вложенность не обещаны.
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
