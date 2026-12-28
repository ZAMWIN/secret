# Заметки по эталону: Telegram Desktop + grammers

Только чтение, ничего не собиралось. Снимки: tdesktop `1fdd0ea143accc8b5d917e95144cfc5f73e06395`,
grammers `fa7692e49f301f16dc671c2f305ac1a32cad1a8e` (ветки master, `--depth 1`).
Все пути ниже — от корня `tg-rs`, внутри `reference/`.
Карта зон эталона: `reference/tdesktop/Telegram/SourceFiles/AGENTS.md`.

## Карта папок (разведка)

- Точка входа: `reference/tdesktop/Telegram/SourceFiles/main.cpp`,
  `reference/tdesktop/Telegram/SourceFiles/core/launcher.cpp`,
  `reference/tdesktop/Telegram/SourceFiles/core/application.cpp`.
- Авторизация: `reference/tdesktop/Telegram/SourceFiles/intro/`
  (`intro_widget.*`, `intro_phone.*`, `intro_code.*`, `intro_password_check.*`,
  `intro_signup.*`); хелпер SRP —
  `reference/tdesktop/Telegram/SourceFiles/core/core_cloud_password.cpp`.
- Данные: `reference/tdesktop/Telegram/SourceFiles/data/data_session.*`,
  `reference/tdesktop/Telegram/SourceFiles/data/data_folder.*`,
  `reference/tdesktop/Telegram/SourceFiles/data/data_histories.*`,
  `reference/tdesktop/Telegram/SourceFiles/history/history.*`.
- Обновления: `reference/tdesktop/Telegram/SourceFiles/api/api_updates.*`,
  `reference/tdesktop/Telegram/SourceFiles/data/data_pts_waiter.*`.
- UI списка чатов: `reference/tdesktop/Telegram/SourceFiles/dialogs/dialogs_widget.cpp`,
  `reference/tdesktop/Telegram/SourceFiles/dialogs/dialogs_inner_widget.cpp`,
  `reference/tdesktop/Telegram/SourceFiles/dialogs/dialogs_list.cpp`,
  `reference/tdesktop/Telegram/SourceFiles/dialogs/ui/dialogs_layout.cpp`.
- UI ленты: `reference/tdesktop/Telegram/SourceFiles/history/history_widget.cpp`,
  `reference/tdesktop/Telegram/SourceFiles/history/history_inner_widget.cpp`,
  `reference/tdesktop/Telegram/SourceFiles/history/view/history_view_list_widget.cpp`
  (в атласе указан `history/view/list_widget.cpp` — не нашел, искал в
  `reference/tdesktop/Telegram/SourceFiles/history/view/`; файл переименован).
- Сессии и локальный диск: `reference/tdesktop/Telegram/SourceFiles/storage/storage_account.cpp`,
  `reference/tdesktop/Telegram/SourceFiles/storage/storage_domain.cpp`,
  `reference/tdesktop/Telegram/SourceFiles/storage/localstorage.cpp`,
  `reference/tdesktop/Telegram/SourceFiles/storage/details/storage_file_utilities.cpp`,
  `reference/tdesktop/Telegram/SourceFiles/mtproto/mtproto_auth_key.cpp`.
- Запросы: `reference/tdesktop/Telegram/SourceFiles/apiwrap.cpp`,
  `reference/tdesktop/Telegram/SourceFiles/api/api_sending.cpp`.

## Auth flow

Вход: `reference/tdesktop/Telegram/SourceFiles/intro/intro_widget.cpp`
(стек шагов `Intro::Step`, переходы `goNext`/`goReplace`), финал —
`reference/tdesktop/Telegram/SourceFiles/intro/intro_step.cpp`.

Последовательность:

1. `PhoneWidget::submit()` — `reference/tdesktop/Telegram/SourceFiles/intro/intro_phone.cpp`:
   `auth.sendCode(phone, api_id, api_hash, code_settings)`, `.handleFloodErrors()`.
   В `phoneSubmitDone()` сохраняются цифры телефона и `phone_code_hash`
   (`Intro::Data`), затем `goNext<CodeWidget>()`.
2. `CodeWidget::submitCode()` — `reference/tdesktop/Telegram/SourceFiles/intro/intro_code.cpp`:
   `auth.signIn(flags, phone, phone_code_hash, code, ...)`. Успех →
   `finish(authorization)`. Есть `auth.resendCode`, `auth.cancelCode`.
3. При ошибке `SESSION_PASSWORD_NEEDED` там же:
   `account.getPassword()` → `gotPassword()` → `Core::ParseCloudPasswordState`
   (`reference/tdesktop/Telegram/SourceFiles/core/core_cloud_password.cpp`) →
   `goReplace<PasswordCheckWidget>()`.
4. `PasswordCheckWidget::passwordChecked()` —
   `reference/tdesktop/Telegram/SourceFiles/intro/intro_password_check.cpp`:
   `Core::ComputeCloudPasswordCheck` (SRP на стороне эталона) →
   `auth.checkPassword(inputCheckPasswordSRP)` → `pwdSubmitDone()`.
5. `Step::finish()` —
   `reference/tdesktop/Telegram/SourceFiles/intro/intro_step.cpp`: разбор
   `auth.authorization` / `auth.authorizationSignUpRequired`, активация
   аккаунта через `Core::App().domain()`, `Local::sync()`.

Ключевые данные между шагами: телефон (digits only), `phone_code_hash`,
`code_length`, `Intro::CloudPasswordState` (srp_id, srp_B, salt, algo, hint),
итоговый `MTPauth_Authorization`.

Ошибки (те же файлы): `PHONE_NUMBER_INVALID`, `PHONE_CODE_INVALID`,
`PASSWORD_HASH_INVALID`, `SRP_ID_INVALID`, `SRP_PASSWORD_CHANGED`;
flood — `MTP::IsFloodError` + `.handleFloodErrors()`.

Что важно для нас: шаги — конечный автомат, состояние шаров между экранами;
2FA только через готовую SRP-функцию, свою криптографию не писать.

## Dialogs

Источник данных: `reference/tdesktop/Telegram/SourceFiles/apiwrap.cpp`
(`ApiWrap::requestDialogs`, `requestMoreDialogs`, `updateDialogsOffset`) —
`messages.getDialogs(offset_date, offset_id, offset_peer, limit, hash)` с
флагами `exclude_pinned`/`folder_id`; ответ кладется в
`Data::Session::applyDialogs` (`reference/tdesktop/Telegram/SourceFiles/data/data_session.cpp`),
список чатов живет в `Data::Folder::chatsList()` —
`reference/tdesktop/Telegram/SourceFiles/data/data_folder.cpp`.
Отображение: `reference/tdesktop/Telegram/SourceFiles/dialogs/dialogs_inner_widget.cpp`.

Сортировка: `reference/tdesktop/Telegram/SourceFiles/dialogs/dialogs_entry.cpp`
(`Entry::updateChatListSortPosition`: `DialogPosFromDate(adjustedChatListTimeId())`,
закрепленные `PinnedDialogPos`, "непрочитанные сверху" `UnreadOnTopDialogPos`) и
`reference/tdesktop/Telegram/SourceFiles/dialogs/dialogs_list.cpp`
(`List::adjustByDate`, `List::sortByDate` — убывание `Row::sortKey`, сам ключ в
`reference/tdesktop/Telegram/SourceFiles/dialogs/dialogs_row.cpp`).

Последнее сообщение: `reference/tdesktop/Telegram/SourceFiles/history/history.cpp`
(`History::chatListMessage`, `setChatListMessageFromLast`,
`computeChatListMessageFromLast`, `requestChatListMessage`,
`setFakeChatListMessageFrom`).

Непрочитанные: `reference/tdesktop/Telegram/SourceFiles/history/history.cpp`
(`unreadCount`, `inboxRead`, `countStillUnreadLocal`), бейджи —
`reference/tdesktop/Telegram/SourceFiles/data/data_folder.cpp`
(`Folder::chatListBadgesState`, `Dialogs::BadgesForUnread`) и
`reference/tdesktop/Telegram/SourceFiles/data/data_unread_value.cpp`;
отправка прочитанного — `reference/tdesktop/Telegram/SourceFiles/data/data_histories.cpp`
(`Histories::sendPendingReadInbox`, `sendReadRequests`).

Что важно для нас: сортируем по дате последнего сообщения, закрепленные —
отдельным приоритетом; "непрочитанные" храним как counter + флаг, а не как
пересчет в UI.

## History

Пагинация вверх: `reference/tdesktop/Telegram/SourceFiles/history/history_widget.cpp`
(`HistoryWidget::firstLoadMessages`, `loadMessages`, `delayedShowAt`,
`preloadHistoryIfNeeded`, `handleScroll`) — `messages.getHistory` с
`offset_id = history->minMsgId()`, `limit = kMessagesPerPage`; вниз —
`loadMessagesDown` (`offset_id = maxMsgId()+1`, `add_offset = -limit`).
Отправка запросов сериализуется в
`reference/tdesktop/Telegram/SourceFiles/data/data_histories.cpp`
(`Histories::sendRequest`), ответы — `ApiWrap::handleMessages` в
`reference/tdesktop/Telegram/SourceFiles/apiwrap.cpp`.

Кэш: сами сообщения живут в `Data::Session` /
`reference/tdesktop/Telegram/SourceFiles/history/history.cpp`
(`addNewToBack`, `loadedAtTop`, `minMsgId`, `maxMsgId`); разреженные списки id —
`reference/tdesktop/Telegram/SourceFiles/data/data_sparse_ids.cpp` и
`reference/tdesktop/Telegram/SourceFiles/storage/storage_sparse_ids_list.cpp`;
фасад — `reference/tdesktop/Telegram/SourceFiles/storage/storage_facade.*`;
постоянная запись — `reference/tdesktop/Telegram/SourceFiles/storage/storage_account.cpp`.

Отображение: `reference/tdesktop/Telegram/SourceFiles/history/history_widget.cpp`,
`reference/tdesktop/Telegram/SourceFiles/history/history_inner_widget.cpp`,
`reference/tdesktop/Telegram/SourceFiles/history/view/history_view_list_widget.cpp`,
элемент сообщения — `reference/tdesktop/Telegram/SourceFiles/history/view/history_view_message.cpp`.

Что важно для нас: один `Vec<Message>` на чат + флаги `loaded_at_top/bottom`,
догрузка по `min_id`, а не перезагрузка всей истории; в MVP текстовый рендер
без media-слоя.

## Send message

От ввода до запроса: `reference/tdesktop/Telegram/SourceFiles/apiwrap.cpp`
(`ApiWrap::sendMessage`). Там же: `nextLocalMessageId()`, `RandomValue<uint64>()`,
`registerMessageRandomId`, `registerMessageSentData`, разбиение на части по лимиту.

Оптимистичное добавление: `history->addNewLocalMessage(...)` в
`reference/tdesktop/Telegram/SourceFiles/apiwrap.cpp` и
`reference/tdesktop/Telegram/SourceFiles/history/history.cpp`
(`History::addNewLocalMessage`). Локальная запись имеет отрицательный/local id
и флаг "отправляется".

Отправка: `reference/tdesktop/Telegram/SourceFiles/data/data_histories.cpp`
(`Histories::sendPreparedMessage`) — `messages.sendMessage` с тем же `random_id`,
в `.done()` вызывается `api->applyUpdates(result, randomId)`.

Подтверждение: `reference/tdesktop/Telegram/SourceFiles/api/api_updates.cpp`
(`Updates::applyUpdates`, кейс `updateShortSentMessage`) →
`feedUpdate(MTP_updateMessageID(id, random_id))` → кейс `updateMessageID` в
`feedUpdate`: `local->setRealId(newId)`, `unregisterMessageRandomId(randomId)`.

Ошибки: `reference/tdesktop/Telegram/SourceFiles/apiwrap.cpp`
(`ApiWrap::sendMessageFail` — `item->sendFailed()`, toast/боксы,
`SLOWMODE_WAIT_*`, `PEER_FLOOD`), `MESSAGE_EMPTY` удаляет локальную запись,
 failures восстанавливают черновик. Flood — `.handleFloodErrors()`.

Что важно для нас: оптимистичный UI + сопоставление по `random_id`, замена local id на
серверный и явный статус failed; это паттерн для `src/tg/`, не для UI.

## Updates / pts / qts / seq

Где: `reference/tdesktop/Telegram/SourceFiles/api/api_updates.h` (поля
`_updatesDate`, `_updatesQts`, `_updatesSeq`, `PtsWaiter _ptsWaiter`,
`_bySeqUpdates`, таймеры) и `reference/tdesktop/Telegram/SourceFiles/api/api_updates.cpp`.
Счетчик pts: `reference/tdesktop/Telegram/SourceFiles/data/data_pts_waiter.h`,
`reference/tdesktop/Telegram/SourceFiles/data/data_pts_waiter.cpp`.

Алгоритм словами:

1. `Updates::applyUpdates` (`api_updates.cpp`): для `updates`/`updatesCombined`
   проверяется seq — старые игнорируются, будущие кладутся в `_bySeqUpdates`
   до таймаута `kWaitForSkippedTimeout`; `updateShortMessage` и
   `feedUpdate` (`updateNewMessage`, `updateEditMessage`, ...) идут через
   `_ptsWaiter.updateAndApply(pts, pts_count)`.
2. `PtsWaiter::check` (`data_pts_waiter.cpp`): `_last = max(_last, pts)`,
   `_count += pts_count`; при `_last == _count` pts считается непрерывным и
   `_good` advances; при расхождении ставится таймер 1s/1000ms и обновление
   кладется в очередь; по таймеру `applySkippedUpdates()` применяет очередь
   без проверки pts.
3. `Updates::setState` обновляет pts/date/qts/seq и разбирает `_bySeqUpdates`.
4. `updatesTooLong`, отсутствующий peer/channel, явный вызов —
   `Updates::getDifference()`: `updates.getDifference(pts=_ptsWaiter.current(),
   date, qts)`; `differenceDone()` обрабатывает `differenceEmpty`,
   `differenceSlice` (повторный getDifference) и `difference` →
   `stateDone()`.
5. `differenceFail()` → `failDifferenceStartTimerFor()` с экспоненциальным
   backoff 1→2→...→64 секунды (`_failDifferenceTimeout`).
6. Для каналов отдельно `Updates::getChannelDifference()` с
   `kChannelGetDifferenceLimit = 100` и своим backoff на канал.

Что grammers дает, что надо делать самим: см. раздел grammers ниже —
pts/qts/seq и getDifference там уже реализованы в `MessageBoxes`;
~~нам нужно только периодически сохранять состояние и не блокировать UI.~~
Подтверждено 2026-11-26: `MessageBoxes` ведет pts/qts/seq
(`reference/grammers/grammers-session/src/message_box/mod.rs`), а
`UpdateStream::next_raw()` сам вызывает `getDifference`
(`reference/grammers/grammers-client/src/client/updates.rs:139,154-156`).
Приложение обязано включить `Client::stream_updates`, сохранить пиры в сессию
(`iter_dialogs`) и записать состояние через `sync_update_state`
(`reference/grammers/grammers-client/src/client/updates.rs:276,289-294`).

## Sessions

Путь: `reference/tdesktop/Telegram/SourceFiles/storage/localstorage.cpp` —
база `cWorkingDir() + "tdata/"`, служебные файлы `tdata/config`, `tdata/prefix`.
Основной файл аккаунта — `tdata/map` (и `map0`/`map1`), читается в
`reference/tdesktop/Telegram/SourceFiles/storage/storage_account.cpp`
(`Account::readMapWith`, `Account::start`, `writeMap`), домен —
`reference/tdesktop/Telegram/SourceFiles/storage/storage_domain.cpp`.

Защита: `reference/tdesktop/Telegram/SourceFiles/storage/details/storage_file_utilities.cpp`
(`PrepareEncrypted`, `DecryptLocal`, `CreateLegacyLocalKey`, `CreateLocalKey`
с Argon2id/PBKDF2): 16 байт SHA-1 от данных как key128 + `aesEncryptLocal`
с локальным `MTP::AuthKey`. Сам auth_key пишется через
`reference/tdesktop/Telegram/SourceFiles/mtproto/mtproto_auth_key.cpp`
(`AuthKey::write`, `countKeyId`). Локальный ключ не пароль пользователя:
пароль (при local passcode) оборачивает этот локальный ключ.
MTP-авторизация сериализуется в `reference/tdesktop/Telegram/SourceFiles/storage/storage_account.cpp`
(`dbiMtpAuthorization`, `serializeMtpAuthorization` в
`reference/tdesktop/Telegram/SourceFiles/main/main_account.cpp`).

Что важно для нас: хранить сессию в `dirs::data_dir()/tg-rs/`, до старта update
loop'а; шифрование на уровне grammers отсутствует — полагаемся на права файла
и (опционально) OS keystore, не на "свой AES".

## Grammers (с чем реально работаем)

Инициализация: `reference/grammers/grammers-client/src/client/net.rs`
(`Client::new`, `Client::with_configuration`), цикл сети —
`reference/grammers/grammers-mtsender/src/sender_pool.rs` (`SenderPool::new`,
`SenderPool::run`). Пример сборки —
`reference/grammers/grammers-client/examples/dialogs.rs`:
`SqliteSession::open` → `SenderPool::new(session, api_id)` → `Client::new(handle)`
→ `tokio::spawn(runner.run())`.
~~`Client::connect` / `sign_in_password` в этой версии **не нашел**, искал в
`reference/grammers/grammers-client/src/lib.rs`, `.../client/client.rs`,
`.../client/net.rs`, `.../client/auth.rs`.~~
Проверено 2026-11-26: `Client::connect` действительно нет; `connect` есть только
как низкоуровневая функция в `reference/grammers/grammers-mtsender/src/sender.rs:129`
и `:587`. `sign_in_password` не найден ни в одном `.rs`; 2FA — это
`Client::sign_in` → `SignInError::PasswordRequired` → `Client::check_password`
(`reference/grammers/grammers-client/src/client/auth.rs:339,356-358,416`).

Авторизация: `reference/grammers/grammers-client/src/client/auth.rs` —
`Client::is_authorized`, `request_login_code`, `sign_in` (возвращает
`SignInError::PasswordRequired(PasswordToken)`), `check_password`,
`bot_sign_in`. SRP-хелперы —
`reference/grammers/grammers-client/src/utils.rs` (`extract_password_parameters`,
`calculate_2fa`). Серия вызовов совпадает с tdesktop: sendCode → signIn →
(SESSION_PASSWORD_NEEDED) → getPassword → checkPassword.

Сессия: `reference/grammers/grammers-session/src/session.rs` (трейт `Session`:
`home_dc_id`, `dc_option`, `updates_state`, `set_update_state`, `cache_peer`),
реализации — `reference/grammers/grammers-session/src/storages/sqlite.rs`
(`SqliteSession::open`) и `.../storages/memory.rs` (`MemorySession`). auth_key
лежит BLOB'ом в колонке `dc_option.auth_key` (таблицы видны в
`sqlite.rs`), шифрования в `reference/grammers/grammers-session/` **не нашел**,
искал в `session.rs`, `session_data.rs`, `storages/`, `types.rs`.
Подтверждено 2026-11-26: совпадения `encrypt`/`decrypt` в
`reference/grammers/grammers-session/src/message_box/adaptor.rs:474` и
`reference/grammers/grammers-session/src/message_box/mod.rs:664` относятся к
secret chats (`updateNewEncryptedMessage`), а не к защите файла сессии.
Состояние обновлений — `UpdateState`/`UpdatesState` в
`reference/grammers/grammers-session/src/types.rs`, запись/чтение —
`reference/grammers/grammers-client/src/client/updates.rs`
(`UpdateStream::sync_update_state`).

Обновления: `reference/grammers/grammers-client/src/client/updates.rs` —
`Client::stream_updates`, `UpdateStream::next`, `next_raw`,
`UpdatesConfiguration { catch_up, update_queue_limit }` (по умолчанию
`catch_up: false`, лимит 100). В `next_raw()` при need →
`updates.getState`, затем `message_box.get_difference()` →
`updates.getDifference` → `apply_difference()`; для каналов
`get_channel_difference()`/`apply_channel_difference()`. Сама логика
pts/qts/seq и gap'ов — `reference/grammers/grammers-session/src/message_box/mod.rs`
(`MessageBoxes::process_updates`, `check_deadlines`, `get_difference`,
`apply_difference`, `get_channel_difference`, `apply_difference_type`),
реэкспорт — `reference/grammers/grammers-session/src/updates.rs`.
Отдельного примера по pts/qts/seq в `examples/` **не нашел**, искал в
`reference/grammers/grammers-client/examples/`; логика встроена в библиотеку.
Подтверждено 2026-11-26: в `D:\tg_rust\reference\grammers\grammers-client\examples`
лежат только dialogs.rs, downloader.rs, echo.rs, inline-pagination.rs, ping.rs,
README.md; поиск `GetDifference|get_difference|pts|qts` по ним не дал совпадений.

Диалоги и история из коробки: `reference/grammers/grammers-client/src/client/dialogs.rs`
(`iter_dialogs`, `mark_as_read`), `reference/grammers/grammers-client/src/client/messages.rs`
(`iter_messages`, `send_message`, `search_messages`).

Примеры: `reference/grammers/grammers-client/examples/dialogs.rs` —
логин + печать диалогов; `.../echo.rs` — бот, `stream_updates` с
`catch_up: true` и ответы; `.../ping.rs` — минимальный пример запроса;
`.../downloader.rs` — выгрузка сообщений и медиа; `.../inline-pagination.rs` —
пагинация inline-кнопками. Папки `reference/grammers/examples/` ~~**не нашел**,
искал в корне клона.~~ Подтверждено 2026-11-26: в корне её действительно нет;
каталог примеров — `D:\tg_rust\reference\grammers\grammers-client\examples`
(путь `lib/grammers-client/examples/` тоже отсутствует).

## Сопоставление tdesktop ↔ grammers

| tdesktop вручную | grammers из коробки |
| --- | --- |
| `api/api_updates.cpp` + `data/data_pts_waiter.cpp` (pts/qts/seq, getDifference, backoff) | `grammers-session/src/message_box/mod.rs` + `client/updates.rs` |
| `apiwrap.cpp::requestDialogs` (пагинация getDialogs) | `client/dialogs.rs::iter_dialogs` |
| `history/history_widget.cpp::loadMessages` | `client/messages.rs::iter_messages` |
| `apiwrap.cpp::sendMessage` + `data_histories.cpp::sendPreparedMessage` + `updateMessageID` | `client/messages.rs::send_message` (random id и подтверждение внутри) |
| `core/core_cloud_password.cpp` (SRP вручную) | `client/auth.rs::check_password` + `utils.rs` |
| `storage/storage_account.cpp` (tdata/map, шифрование) | `grammers-session/src/storages/sqlite.rs` (plaintext BLOB) |

## Что берем в наш проект

1. Порядок шагов логина и явную передачу `phone_code_hash`/`PasswordToken`
   между экранами (`src/tg/`), по образцу
   `reference/tdesktop/Telegram/SourceFiles/intro/`.
2. Оптимистичное сообщение с `random_id` и заменой локального id на серверный —
   `reference/tdesktop/Telegram/SourceFiles/apiwrap.cpp` и
   `reference/tdesktop/Telegram/SourceFiles/api/api_updates.cpp`.
3. Сортировку диалогов по времени последнего сообщения + отдельный приоритет
   закрепленных — `reference/tdesktop/Telegram/SourceFiles/dialogs/dialogs_entry.cpp`.
4. Пагинацию истории по `min_msg_id` с флагами загруженности краёв —
   `reference/tdesktop/Telegram/SourceFiles/history/history_widget.cpp`.
5. Экспоненциальный backoff на ошибки difference/FLOOD_WAIT —
   `reference/tdesktop/Telegram/SourceFiles/api/api_updates.cpp`.
6. Сохранение сессии до старта update loop'а; итератор обновлений держим в
   отдельной tokio-задаче и шлем `AppEvent` в канал.

## Что НЕ берем (анти-паттерны для нас)

1. Свой SRP/PBKDF2/AES — `reference/tdesktop/Telegram/SourceFiles/core/core_cloud_password.cpp`
   и `.../storage/details/storage_file_utilities.cpp`; у нас
   `reference/grammers/grammers-client/src/client/auth.rs`.
2. Ручную реализацию pts/qts/seq — тdesktop делает это в
   `reference/tdesktop/Telegram/SourceFiles/data/data_pts_waiter.cpp`, у нас
   `reference/grammers/grammers-session/src/message_box/mod.rs`.
3. Многоаккаунтность, папки, форумы, темы, stories, media-слой —
   `reference/tdesktop/Telegram/SourceFiles/data/data_folder.cpp`,
   `.../data/data_forum.cpp`, `.../history/view/media/`: вне MVP.
4. Qt/rpl-реактивность и "все состояние в UI" —
   `reference/tdesktop/Telegram/SourceFiles/dialogs/dialogs_inner_widget.cpp`;
   у нас `AppState` в `Arc<RwLock<_>>`, пишет только `src/tg/`.
5. Прямое чтение `.env` или логирование секретов — см.
   `D:/tg_rust/AGENTS.md`; в эталоне credentials в
   `reference/tdesktop/Telegram/SourceFiles/core/core_cloud_password.cpp`
   не используются, API id/hash приходят из
   `reference/tdesktop/Telegram/SourceFiles/intro/intro_phone.cpp`.

## grammers verification (2026-11-26)

- Clone: `https://github.com/Lonami/grammers` (origin fetch+push), commit
  `fa7692e49f301f16dc671c2f305ac1a32cad1a8e`, date `2026-02-10 18:39:35 +0100`.
  `git ls-remote --heads origin` вернул ветки без ошибки, а
  `git ls-remote origin refs/heads/master` совпал с локальным HEAD. Клон жив,
  131 файл `.rs`, пример `dialogs.rs` на месте — переклонирование не нужно.
- Client::connect: у `Client` нет; низкоуровневые функции
  `reference/grammers/grammers-mtsender/src/sender.rs:129` и
  `reference/grammers/grammers-mtsender/src/sender.rs:587`. Конструктор —
  `reference/grammers/grammers-client/src/client/net.rs:53` (`Client::new`),
  `:58` (`Client::with_configuration`).
- sign_in: `reference/grammers/grammers-client/src/client/auth.rs:339`
  (`Client::sign_in`), ветка 2FA — `:356-358`, `check_password` — `:416`.
- sign_in_password: нет ни одного совпадения по всем `.rs` (проверено
  `Get-ChildItem -Recurse -Filter *.rs | Select-String "sign_in_password"`).
- Session impl: `reference/grammers/grammers-session/src/session.rs:22`
  (трейт `Session`), `reference/grammers/grammers-session/src/storages/sqlite.rs:33`
  (`SqliteSession`), `reference/grammers/grammers-session/src/storages/memory.rs`
  (`MemorySession`).
- Update stream API: `reference/grammers/grammers-client/src/client/updates.rs:80`
  (`UpdateStream`), `:94` (`next`), `:102` (`next_raw`), `:298`
  (`Client::stream_updates`), `:276` (`sync_update_state`).
  pts tracking: есть — `reference/grammers/grammers-session/src/message_box/mod.rs`
  (`MessageBox::{Common,Secondary,Channel}`, `set_pts`, `State`); состояние
  пишется в сессию через `Session::updates_state`
  (`reference/grammers/grammers-session/src/session.rs:81`,
  `reference/grammers/grammers-session/src/storages/sqlite.rs:367`,
  `reference/grammers/grammers-session/src/storages/memory.rs:75`).
- getDifference: вызывается граммерс автоматически — да, но только внутри
  `UpdateStream`: `reference/grammers/grammers-client/src/client/updates.rs:139`
  (`message_box.get_difference()`), `:154-156` (`client.invoke(&request)` →
  `apply_difference`); запрос строится в
  `reference/grammers/grammers-session/src/message_box/mod.rs:606-625`.
  Если приложение читает сырой `mpsc::UnboundedReceiver<UpdatesLike>` напрямую,
  gap-handling не работает; для recovery нужны пиры в кэше сессии
  (`reference/grammers/grammers-client/src/client/updates.rs:289-294`).
- Examples: `D:\tg_rust\reference\grammers\grammers-client\examples`
  (dialogs.rs, downloader.rs, echo.rs, inline-pagination.rs, ping.rs, README.md).
