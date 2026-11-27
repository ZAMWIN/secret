# Roadmap tg-rs

Состояние на 2026-11-27. Документ отвечает на вопрос «что делать дальше» после
того, как реальные диалоги и история уже приходят из Telegram. Текущий срез
фич — [FEATURES.md](FEATURES.md), архитектурные инварианты —
[ARCHITECTURE.md](../ARCHITECTURE.md), разведка эталона —
[tdesktop-notes.md](research/tdesktop-notes.md).

## Принципы планирования

1. Один этап = один вертикальный срез; статус фичи в `FEATURES.md` меняется
   только после теста и проверки в реальном клиенте.
2. Сначала тест, затем реализация. Каждый новый модуль — с doc-комментариями
   и хотя бы одним тестом (AGENTS.md, правила 5 и 7).
3. UI никогда не вызывает grammers и не блокируется сетью: только `AppEvent`
   и `UserAction` через каналы; `AppState` пишет исключительно `src/tg/`.
4. Новые зависимости — только после отдельного вопроса пользователю. Без
   `chrono`, `tantivy`, `wasmtime` и медиа-кодеков этапы остаются в рамках
   уже объявленного стека.
5. Никаких секретов в коде и логах; `.env` читается только через `dotenvy`,
   перед пушем — `gitleaks git .`.

## Что дал анализ `reference/tdesktop/Telegram/SourceFiles/`

Пути ниже относительно `Telegram/SourceFiles/`; имена файлов и функций взяты из
карты зон эталона (`SourceFiles/AGENTS.md`) и прямого чтения кода.

### Основы UI

- Аватарки: `data/data_peer.cpp` (`PeerData::setUserpic`, `userpicCloudImage`,
  `paintUserpic`), `ui/userpic_view.h` / `ui/userpic_view.cpp`
  (`PeerUserpicView`, `ValidateUserpicCache`: кэш на виджет, маски, DPR),
  `dialogs/dialogs_row.cpp`, `dialogs/ui/dialogs_video_userpic.cpp`.
- Время: `history/view/history_view_bottom_info.cpp` (`layoutDateText`),
  `history/history_item_helpers.cpp` (`ItemDateTime`, `ItemDateText`),
  `ui/text/format_values.cpp` (`FormatDialogsDate`: часы <20 ч, день недели
  <7 дней, дата), `dialogs/dialogs_entry.cpp` (`ResolveDateText`).
- Галочки: `history/view/history_view_bottom_info.cpp` (часы → одна галочка →
  две галочки по флагам `Sending`/`unread`/`OutLayout`),
  `ui/chat/chat_style.style` и `ui/chat/chat_style.cpp` (иконки и инверсия
  для тёмных пузырей), `api/api_who_reacted.cpp` (дата прочтения).
- Перенос текста: `history/history_item.cpp` (`TextWithEntities`),
  `history/view/history_view_element.cpp` (`Ui::Text::String`,
  `textHeightFor(width)`, `maxWidth`), `history/view/history_view_message.cpp`
  (`bubbleTextWidth`, `paintText`), `ui/text/text_options.cpp`,
  `ui/item_text_options.cpp`.
- Пузыри и стиль чата: `ui/chat/chat_style.cpp`, `ui/chat/chat_style.style`;
  эталон не хардкодит размеры в коде.
- Поле ввода: `history/view/controls/history_view_compose_controls.cpp` / `.h`
  (многострочный `Ui::InputField`, autocomplete, кнопки send/emoji),
  `chat_helpers/message_field.cpp`, `chat_helpers/field_autocomplete.cpp`,
  `data/data_drafts.cpp` (черновики).
- Важная оговорка: подмодуль `lib_ui` в этом клоне пуст — настоящая реализация
  `Ui::Text::String` и `Ui::InputField` недоступна, видны только места вызова.
  Перенос текста и форматирование придётся делать на стороне Slint/Rust, а не
  копировать из эталона.

### Навигация и списки

- Папки/фильтры: `data/data_folder.h`, `data/data_chat_filters.h`,
  `window/window_filters_menu.cpp`, `ui/widgets/chat_filters_tabs_strip.cpp`,
  `boxes/filters/edit_filter_box.cpp`, `api/api_chat_filters.cpp`,
  `settings/sections/settings_folders.cpp`.
- Архив: `Data::Folder` (`kId = 1`) в `data/data_folder.h`,
  `dialogs/dialogs_archive_slide.cpp`, `dialogs/dialogs_inner_widget.cpp`,
  `window/window_main_menu.cpp`, `window/window_peer_menu.cpp`.
- Поиск: `dialogs/dialogs_inner_widget.cpp` (глобальный),
  `data/data_search_controller.h` (`Api::SearchController`, sparse-id кэш),
  `data/data_search_calendar.h`, `api/api_messages_search.cpp`,
  `history/view/controls/history_view_compose_search.cpp` (локальный).
- Контекстные меню: `window/window_peer_menu.cpp`,
  `history/view/history_view_context_menu.cpp`, `menu/menu_send.cpp`,
  `dialogs/dialogs_inner_widget.cpp`.
- Основа списка: `dialogs/dialogs_entry.h`, `dialogs/dialogs_key.h`,
  `dialogs/dialogs_list.h`, `dialogs/dialogs_main_list.h`
  (`IndexedList` + `PinnedList` на каждый `FilterId`).

### Медиа

- Фото: `api/api_sending.cpp` (`SendExistingPhoto`, `messages.sendMedia`),
  `storage/localimageloader.cpp` (подготовка локального файла),
  `data/data_photo.cpp` и `data/data_photo_media.cpp` (модель и загрузчик),
  `history/view/media/history_view_photo.cpp` (отображение в пузыре),
  `media/view/media_view_overlay_widget.cpp` (просмотр на весь экран).
- Видео: `media/streaming/media_streaming_player.cpp`,
  `media/streaming/media_streaming_loader_mtproto.cpp`,
  `history/view/media/history_view_gif.cpp`; подготовка —
  `storage/storage_media_prepare.cpp`, кодирование — `media/media_video_encode.cpp`.
- Голосовые: `media/audio/media_audio_capture.cpp` (запись),
  `history/view/controls/history_view_voice_record_bar.cpp` (панель записи),
  `media/player/media_player_instance.cpp` (проигрывание),
  `history/view/media/history_view_document.cpp` (волновая форма).
- Стикеры: `data/stickers/data_stickers.cpp` (наборы),
  `chat_helpers/stickers_list_widget.cpp`, `chat_helpers/stickers_lottie.cpp`
  (Lottie/WebM), `history/view/media/history_view_sticker.cpp`.
- Эмодзи: `chat_helpers/emoji_list_widget.cpp`,
  `chat_helpers/emoji_suggestions_widget.cpp` (в поле ввода),
  `chat_helpers/emoji_picker_overlay.cpp`, `chat_helpers/emoji_keywords.cpp`.
- Кэш и загрузки: `storage/file_download.h`, `storage/file_download_mtproto.cpp`,
  `storage/download_manager_mtproto.cpp`, `storage/file_upload.cpp`,
  `ui/image/image_location.h`; лимиты `kMaxFileInMemory` /
  `kMaxStickerBytesSize` — ориентир для наших границ кэша.
- Медиа-слой эталона опирается на FFmpeg/OpenAL/Lottie; в tg-rs его нет и он
  не добавляется без отдельного решения — сначала минимальный слой загрузки,
  кэша и статичного превью.

### Сеть

- Отправка: `apiwrap.cpp` (`ApiWrap::sendMessage`, `registerMessageRandomId`,
  `sendMessageFail`), `api/api_sending.cpp`, `data/data_histories.cpp`
  (`sendPreparedMessage`), подтверждение — `api/api_updates.cpp`
  (`updateMessageID` → `setRealId`).
- Правка: `api/api_editing.cpp` (`EditTextMessage`, `EditCaption`,
  `EditMessageWithUploadedMedia`), согласование доступа —
  `history/view/history_view_context_menu.cpp`, ввод — `boxes/edit_caption_box.cpp`.
- Удаление: `data/data_histories.cpp` (`deleteMessages`),
  `boxes/delete_messages_box.cpp`, `history/view/history_view_context_menu.cpp`,
  TTL — `data/components/ephemeral_messages.cpp`.
- Обновления: `api/api_updates.cpp` (`applyUpdates`, `getDifference`,
  `getChannelDifference`), `api/api_updates.h`, `data/data_pts_waiter.cpp`,
  backoff на `FLOOD_WAIT` и гэпы.
- У нас эту роль выполняет grammers: `Client::stream_updates`,
  `UpdateStream::sync_update_state`, `MessageBoxes` в сессии. Приложение обязано
  подписаться на поток **после** сохранения сессии и пиров.

### Продвинутое

- Настройки: `settings/sections/settings_main.cpp`,
  `settings/sections/settings_advanced.cpp`, `settings/settings_builder.cpp`,
  `settings.cpp` (`Core::Settings`), `storage/localstorage.cpp`.
- Темы: `window/themes/window_theme.cpp`, `window_themes_embedded.cpp`,
  `window_themes_cloud_list.cpp`, `window_theme_editor.cpp`; в tg-rs пока
  одна жёстко заданная палитра в `ui/theme.slint`.
- Профили: `info/profile/info_profile_widget.cpp`,
  `info/profile/info_profile_inner_widget.cpp`,
  `info/profile/info_profile_cover.cpp`, `info/profile/info_profile_actions.cpp`,
  модель — `data/data_user.cpp`.
- Звонки: `calls/calls_instance.cpp`, `calls/calls_call.cpp`,
  `calls/calls_panel.cpp`, `calls/calls_emoji_fingerprint.cpp`; сигналинг
  `phoneCall*` и медиа-стек tgcalls — отдельная подсистема.

## Сводка этапов

| Версия | Название | Фокус | Главный критерий готовности |
| --- | --- | --- | --- |
| v0.2 | UI Fixes | Внешний вид и читаемость ленты | Текст переносится, видны время/галочки, поиск-поле на месте |
| v0.3 | Sending & Live | Отправка и живые обновления | Сообщение уходит и приходит без перезапуска |
| v0.4 | Organization | Порядок и группировка чатов | Архив, папки и закрепление работают на реальных данных |
| v0.5 | Media | Вложения | Фото, стикеры и эмодзи отображаются и отправляются |
| v1.0 | Rust Features | Авторская фишка проекта | Vim-навигация, поиск, плагины и замер памяти |

## v0.2 — UI Fixes

Цель: сделать существующий экран похожим на десктопный клиент, не меняя
сетевую логику.

- [x] **Word wrap.** В `ui/app.slint` убрать фиксированную `height: 40px` у
      пузыря; включить перенос по словам (свойство `Text.wrap`) и считать высоту
      из текста. Тест: длинное сообщение не обрезается и не ломает соседние.
- [x] **Время сообщений.** Добавить поле времени в `MessageInfo`
      (`src/tg/client.rs`), пробросить через `AppEvent::History` →
      `ChatMessage` → ленту. Формат `HH:MM` — сначала без новых зависимостей;
      вопрос о `chrono` решается отдельно. Тест: форматирование и проброс
      в `src/ui/mod.rs`.
- [x] **Галочки прочтения.** Расширить `MessageInfo` статусом прочтения,
      получить его из TL-полей сообщения, отрисовать «✓/✓✓» в правом нижнем
      углу исходящего пузыря (по образцу `history/view/history_view_message.cpp`).
      Тест: соответствие статуса из TL в модели и в UI.
- [ ] **Картинки-аватарки.** Загрузить реальную фотографию пира, кэшировать
      в `dirs::data_dir()/tg-rs/`, отрисовать через `Image` в
      `ui/widgets.slint`. Если API grammers не даёт фото для всех типов пиров —
      оставить буквенный фолбэк и зафиксировать ограничение в docs. Тест:
      фолбэк и путь к файлу.
- [x] **Поле ввода сообщения.** Подключить существующий `DarkInput` в ленте к
      `UserAction` (без отправки — отправка придёт в v0.3); Enter и пустой
      ввод не должны создавать actions. Тест на обработчик.
- [ ] **Панель поиска (визуально).** Поле поиска в сайдбаре над списком чатов,
      без запросов к серверу; отдельный `UserAction` появляется в v0.4/v1.0.
      Тест: присутствие в Slint-разметке/снимке.
- [ ] Обновить `FEATURES.md`: «Базовый UI» → Done, выполненные строки → Done.

Риски: Slint не умеет автоматически переносить текст в `Text` без явного
`wrap`; загрузка аватарок не должна блокировать UI (только tokio + канал).

Фактическое выполнение (v0.2): время берётся из TL-поля `date` и показывается
в UTC — локальный пояс требует новой зависимости и пока не добавлен; флага
`is_read` у сообщения в grammers 0.12 нет, поэтому признак прочтения выводится
из `dialog.read_outbox_max_id`. Отправка текста из v0.3 уже подключена к тому же
полю ввода, но без оптимистичной локальной записи.

## v0.3 — Sending & Live

Цель: сообщения отправляются и появляются сами, без опроса и перезапуска.

- [ ] **Отправка текста (оптимистичная).** Новый `UserAction::SendText`
      и вызов `Client::send_message` в `src/tg/`. Локальная запись с
      отрицательным id и `random_id`, замена на серверный id по
      `updateMessageID`, явный статус `failed` (паттерн `apiwrap.cpp`).
      Тесты: сопоставление `random_id`, замена id, очистка при ошибке.
- [x] **Лента обновлений.** Запустить `Client::stream_updates` в отдельной
      tokio-задаче **после** сохранения `SqliteSession` и пиров; слать
      `AppEvent::NewMessage` / `AppEvent::MessageUpdated` в UI; вызывать
      `sync_update_state`; на FLOOD_WAIT/difference — backoff без бомбардировки
      сервера. Тесты: порядок событий и сохранение состояния.
- [ ] Взаимная проверка: два клиента, отправка в обе стороны, рестарт одного
      клиента без потери pts/qts/seq.

Риски: гэпы обновлений (`updates.getDifference`) и гонка замены локального id;
вся логика — в `src/tg/`, UI только получает снимки.

## v0.4 — Organization

Цель: научить клиент работать с большим числом чатов.

- [x] **Закрепление чатов.** Флаг `pinned` в модели диалога и приоритет в
      сортировке (`dialogs/dialogs_pinned_list.h`, `dialogs/dialogs_entry.cpp`).
      Тест: закреплённый чат выше свежего незакреплённого.
- [x] **Архив.** Выделенное хранилище `FolderId` и представление «Archived
      chats», action «архивировать/разархивировать» из меню чата
      (`data/data_folder.h`, `window/window_peer_menu.cpp`). Тест: чат уходит
      из основного списка и возвращается.
- [ ] **Папки.** Набор фильтров (`Data::ChatFilter`) с правилами
      include/exclude, вкладки в сайдбаре, список на каждый `FilterId`
      (`data/data_chat_filters.h`, `dialogs/dialogs_main_list.h`). Тест:
      один и тот же чат в двух папках и вне папок.
- [ ] **Локальный поиск** (как продолжение панели из v0.2) и **контекстное
      меню** как опциональные улучшения этого этапа.

Риски: qts/pts не должны сбрасываться при переключении папки; не хранить
состояние папок только в UI.

Фактическое выполнение (v0.4): закрепление, архив и аватарки сделаны на
реальных TL-полях; папки пока только локальная фильтрация кэша по `folder_id`,
типу пира и флагу закрепления — серверные `messages/getDialogFilters` не
запрошены, поэтому пункт «Папки» остаётся открытым.

## v0.5 — Media

Цель: перестать показывать `[Media]`/`[Sticker]` вместо содержимого.

- [ ] **Отправка/получение фото.** Минимальный слой загрузки и кэша файлов
      под `dirs::data_dir()/tg-rs/` + превью в ленте; только после одобрения
      новых зависимостей для декодирования. Тест: round-trip кэша.
- [ ] **Стикеры.** Отображение статичного стикера по метаданным из TL;
      анимация (Lottie/WebM) — отдельная задача. Тест: разбор метаданных.
- [ ] **Эмодзи-панель.** Сначала вставка из локального набора в поле ввода,
      затем отправка; без тяжёлых зависимостей. Тест: вставка и отправка.

Риски: лимит памяти на кэш медиа и отсутствие FFmpeg в стеке; видео и
голосовые вынесены за горизонт v1.0.

## v1.0 — Rust Features

Цель: превратить преимущество Rust из «лёгкого бинарника» в продуктовую фишку.

- [ ] **Vim-навигация.** `j/k` по списку и ленте, `Enter` — открыть чат,
      `i` — фокус ввода, `Esc` — выход; режим обрабатывается в UI-слое,
      действия уходят через `UserAction`. Тесты на mapping клавиш.
- [ ] **Tantivy-поиск.** Локальный индекс сообщений, синхронизированный с
      `AppState`, поиск по чату и глобально; новая зависимость — только с
      одобрения. Тесты: индексация, поиск, удаление записи.
- [ ] **WASM-плагины.** Host ABI, песочница и ограничение памяти/времени;
      отдельный ADR до реализации. Тест: минимальный плагин и отказ по лимиту.
- [ ] **Ультра-низкое потребление памяти.** Профилировщик RSS, границы
      кэшей диалогов/истории/медиа, связь с v0.5; отчёт с замерами до/после.

## За горизонтом v1.0

Эти Todo-фичи из `FEATURES.md` не попали в перечисленные выше этапы, потому
что требуют новых подсистем или зависимостей и должны планироваться отдельно:

| Фича | Причина |
| --- | --- |
| Видео, голосовые сообщения | Декодирование/кодирование и аудио-стек (аналог `media/` + FFmpeg) |
| Редактирование, удаление сообщений | Расширение send/update-конвейера v0.3 и confirmation-box'ов |
| Настройки, темы, профили | Требуют дизайн-системы и сохранения пользовательских настроек |
| Звонки | WebRTC/E2E/сигналинг (`calls/`, `lib_webrtc/`) — отдельный крупный проект |
| Поиск глобальный до Tantivy | ждёт индекс v1.0; в v0.2 только визуальная панель |

## Порядок и точки контроля

- Этапы идут строго по возрастанию версии: каждый следующий опирается на
  предыдущий; v1.0 можно начинать только после v0.3 (нужен поток событий).
- После каждого этапа: `cargo fmt --all`, `cargo test --all`, `cargo check --all`,
  `gitleaks git .`, обновление `FEATURES.md`, коммит в стиле `feat(tg): ...` /
  `fix(ui): ...` / `docs: ...`.
- Любой этап, который требует новой зависимости, останавливается и уходит
  пользователю на согласование до изменения `Cargo.toml`.
