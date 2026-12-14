# tg-rs

> Owner decision (2026-12-14 +04:00): former gate markers are kept in HTML comments only; public development proceeds. Live checks are not claimed as passed - PASS entries stay in the evidence journal.

Independent native Telegram client for Windows: Rust/Iced UI and app state,
protocol in TDLib (C++) via the vendored `tdlib-rs`. Not a fork of Telegram
Desktop; the interface converges toward its familiar behavior. Keyboard-first.

## Status

- **Public development:** the repository is open for public development as of
  2026-12-14 (owner decision). Release gates and their evidence live in
  [MVP.md](docs/MVP.md) and [PROGRESS.md](docs/PROGRESS.md); live results are
  recorded there and are not claimed in this README.
- **TDLib is the default backend** (ADR 0009/0010). grammers is a **frozen
  escape hatch** (`TG_BACKEND=grammers`, no new features) that retires only
  after the ADR 0010 live-smoke gate passes.
- **tiny-skia is the default renderer** (ADR 0011); wgpu is opt-in
  (`ICED_BACKEND=wgpu` or the Settings preference, pinned to DX12 on Windows
  when unset).
- **Design port (2026-12-13):** the interface is ported module-by-module
  from Telegram Desktop (palette/metrics/assets, see
  [DESIGN.md](docs/DESIGN.md)) — multi-page Settings with proxy and
  folder management, pinned-message bar, block/unblock, a light
  day-blue theme (Settings → Theme), and a Windows tray icon with
  balloon notifications in real mode.
- "Fully memory-safe" is not claimed: generated `tdlib-rs` code contains
  unwraps, contained by `td_core::call` (panics become typed errors).

## Documentation

Start with the [documentation map](docs/INDEX.md). Key documents:

| Area | Documents |
| --- | --- |
| Product and release | [MVP.md](docs/MVP.md), [ROADMAP.md](docs/ROADMAP.md), [BACKLOG.md](docs/BACKLOG.md), [FEATURES.md](docs/FEATURES.md) |
| Architecture and decisions | [ARCHITECTURE.md](docs/ARCHITECTURE.md), [ADR index](docs/adr/README.md), [decision ledger](docs/decisions/DECISIONS.md) |
| Evidence and verification | [PROGRESS.md](docs/PROGRESS.md), [STATUS.md](docs/STATUS.md), [MANUAL_TESTS.md](docs/MANUAL_TESTS.md), [AUDIT.md](docs/AUDIT.md), [verification](docs/verification.md) |
| Design and provenance | [DESIGN.md](docs/DESIGN.md), [PORTING.md](PORTING.md), [porting details](docs/PORTING-details.md), [icon notice](assets/icons/NOTICE.md) |
| Memory and storage | [MEMORY.md](docs/MEMORY.md), [STORAGE.md](docs/STORAGE.md) |
| tdlib-rs vendor | [vendor README](vendor/README.md), [current state](docs/TDLIB_RS_VENDOR.md), [cookbook](docs/tdlib-cookbook.md), [library pass](docs/lib/README.md) |
| Reports | [FINAL_REPORT.md](docs/FINAL_REPORT.md), [HANDOFF.md](docs/HANDOFF.md) |

## Setup

1. Get `api_id` / `api_hash` from https://my.telegram.org (API development tools).
2. Copy `.env.example` to `.env` and fill in `TG_API_ID` and `TG_API_HASH`.
3. Run `cargo run` with Rust 1.88 or later. The GUI login flow (phone → code →
   2FA) is used when no session exists.

## Offline smoke

`cargo run -- --mock` starts the Iced shell against in-process fixtures: no
network, no session file and no credentials. The real account is never
contacted by tests.

`cargo run -- --mock --smoke` self-exits after the smoke timer (the
`just smoke` recipe); it is the automated exit-0 smoke check.

`cargo run -- --mem-report` runs the **headless** offline workload and prints
startup, loaded working-set and scroll timings for that workload only. It
does **not** reflect GUI memory (no renderer, no tdjson in that path). See
[FINAL_REPORT.md](docs/FINAL_REPORT.md) and the metric vocabulary in
[MEMORY.md](docs/MEMORY.md).

## Proxy (tg-ws-proxy)

`tg-ws-proxy` exposes only an MTProto listener on `127.0.0.1:1443` with a `dd`
secret. tg-rs starts a local SOCKS5-to-MTProto bridge on `127.0.0.1:1081`.

1. Start `tg-ws-proxy` and copy its `dd<hex>` secret.
2. In `.env` set `TG_PROXY_URL=socks5://127.0.0.1:1081`,
   `TG_MT_PROXY_SECRET=dd<32 hex chars>` and optionally
   `TG_MT_PROXY_ADDR=127.0.0.1:1443`.
3. Run `cargo run -- --login` for an existing session-creation flow, or start
   the GUI normally.

With the TDLib backend (the default) there are three routes, switchable
with the **Proxy** button on the login screen (Direct / MTProto / SOCKS
bridge); switching reconnects in place. Environment precedence when no
button was pressed: `TG_PROXY_URL` set → SOCKS bridge route (the
legacy path, local bridge on `127.0.0.1:1081`); else
`TG_MT_PROXY_SECRET` set → **native MTProto proxy** via TDLib
`addProxy`/`ProxyTypeMtproto` directly to `TG_MT_PROXY_ADDR`
(default `127.0.0.1:1443`, e.g. tg-ws-proxy), no bridge; else direct
connection (for example through a VPN), which calls TDLib `disableProxy`
so a proxy from a previous session on the shared client does not linger.
Forcing a route without its env config fails with a named error
(e.g. “SOCKS route selected but TG_PROXY_URL is not set”) instead of
silently falling back. Route failures are named in the login error and
connection states are logged at `td_core::session` under `RUST_LOG=debug`.

Traffic per route:

- Direct: `tdjson -> Telegram DC` (optionally via the user's VPN).
- Native MTProto: `tdjson addProxy(MTProto, TG_MT_PROXY_ADDR) -> tg-ws-proxy -> WSS -> Telegram DC`.
- SOCKS bridge (legacy): `tdjson -> SOCKS5:1081 -> obfuscated2 -> 127.0.0.1:1443 -> tg-ws-proxy -> WSS -> Telegram DC`
  (the frozen grammers path uses the same bridge).

Live discrimination of the three routes is outstanding (owner smoke). <!-- Manual-pending -->

## Build

- `cargo build` — no C++ toolchain needed for the pinned Windows build:
  vendored `tdlib-rs` 1.4.0 downloads tdjson 1.8.61 with a SHA-256 pin
  into a per-user cache (`%LOCALAPPDATA%\tg-rs\td-cache`). See
  [vendor/README.md](vendor/README.md), [PORTING.md](PORTING.md) and
  [TDLIB_RS_REVIEW.md](docs/TDLIB_RS_REVIEW.md).
- `cargo test --all` — offline app, layout and protocol-fixture tests.
  Test counts are not restated here; the current run is recorded in
  [PROGRESS.md](docs/PROGRESS.md).
- `just check` — format, strict Clippy and tests.
- Panel geometry lives in `data_dir/tg-rs/config.toml`; delete it to restore the
  Telegram Desktop preset.

## Memory (honest frame, no absolute promises)

Metric names matter (see [MEMORY.md](docs/MEMORY.md)): headless
`--mem-report` loaded working-set ≠ Task Manager Working Set ≠ WMI
`WorkingSetPrivate`. Indicative recorded figures: headless mock
`--mem-report` ~13–14 MiB loaded; release GUI Working Set depends on the
renderer (tiny-skia ~110 MB real vs wgpu ~220–280 MB real on the owner's
machine). The numeric memory budget is **≤200 MB Private Working Set**
(release GUI, after-scroll scenario; decided 2026-12-12 — see
[MVP.md](docs/MVP.md) and [MEMORY.md](docs/MEMORY.md) §0); no absolute
“low memory” promise is made beyond that gate.

## Security

- `.env` and session files are gitignored; `envsitter-guard` blocks agent access.
- A pre-commit hook runs `gitleaks protect --staged` and rejects secrets.
- The TDLib database at rest is **plaintext** (`database_encryption_key = ""`):
  an accepted decision for this personal client. <!-- OWNER DECISION --> Protection is the
  Windows user account on `%APPDATA%\tg-rs\tdlib`.
- Files open in the system player only through an extension allowlist
  (`links::is_openable_media_path`); executables/scripts are denied outright.
- User-facing errors redact absolute filesystem paths
  (`sanitize_error_text`, audit A08 closed in code).

## License

GPL-3.0-or-later (owner-confirmed 2026-12-12: keep the declared
or-later text; tdesktop-derived ported code remains under its own
GPLv3 + OpenSSL-exception terms as cited in PORTING/NOTICE). See [LICENSE](LICENSE),
[NOTICE](NOTICE), [PORTING.md](PORTING.md), `assets/icons/NOTICE.md` and
[vendor/README.md](vendor/README.md).

---

# tg-rs — русская версия

> Решение владельца (2026-12-14 +04:00): прежние маркеры гейтов оставлены только в HTML-комментариях; разработка продолжается в публичном репозитории. Живые проверки не объявлены пройденными — результаты PASS фиксируются в журнале доказательств.

Независимый нативный клиент Telegram для Windows: Rust/Iced для интерфейса и состояния приложения, протокол на TDLib (C++) через вендорированный `tdlib-rs`. Это не форк Telegram Desktop; интерфейс сходится к его привычному поведению. Управление с клавиатуры.

## Статус

- **Публичная разработка:** репозиторий открыт для публичной разработки с 2026-12-14 (решение владельца). Гейты релиза и их доказательства — в [MVP.md](docs/MVP.md) и [PROGRESS.md](docs/PROGRESS.md); результаты живых проверок записываются там и не утверждаются в этом README.
- **TDLib — backend по умолчанию** (ADR 0009/0010). grammers — **замороженный запасной путь** (`TG_BACKEND=grammers`, новые функции не добавляются); он упраздняется только после прохождения live-smoke гейта ADR 0010.
- **tiny-skia — рендерер по умолчанию** (ADR 0011); wgpu включается опционально (`ICED_BACKEND=wgpu` или настройка в Settings; на Windows без явной настройки закреплён DX12).
- **Порт дизайна (2026-12-13):** интерфейс портируется модуль за модулем из Telegram Desktop (палитра, метрики, ассеты — см. [DESIGN.md](docs/DESIGN.md)): многостраничные Settings с прокси и папками, панель закреплённого сообщения, блокировка/разблокировка, светлая тема day-blue (Settings → Theme) и иконка в системном трее Windows с уведомлениями в реальном режиме.
- «Полная безопасность памяти» не заявляется: сгенерированный код `tdlib-rs` содержит `unwrap`, изолированные через `td_core::call` (panic превращаются в типизированные ошибки).

## Документация

Начните с [карты документации](docs/INDEX.md). Ключевые документы:

| Область | Документы |
| --- | --- |
| Продукт и релиз | [MVP.md](docs/MVP.md), [ROADMAP.md](docs/ROADMAP.md), [BACKLOG.md](docs/BACKLOG.md), [FEATURES.md](docs/FEATURES.md) |
| Архитектура и решения | [ARCHITECTURE.md](docs/ARCHITECTURE.md), [указатель ADR](docs/adr/README.md), [реестр решений](docs/decisions/DECISIONS.md) |
| Доказательства и проверка | [PROGRESS.md](docs/PROGRESS.md), [STATUS.md](docs/STATUS.md), [MANUAL_TESTS.md](docs/MANUAL_TESTS.md), [AUDIT.md](docs/AUDIT.md), [проверка](docs/verification.md) |
| Дизайн и происхождение | [DESIGN.md](docs/DESIGN.md), [PORTING.md](PORTING.md), [детали портинга](docs/PORTING-details.md), [уведомление об иконках](assets/icons/NOTICE.md) |
| Память и хранилище | [MEMORY.md](docs/MEMORY.md), [STORAGE.md](docs/STORAGE.md) |
| Вендор tdlib-rs | [README вендора](vendor/README.md), [текущее состояние](docs/TDLIB_RS_VENDOR.md), [cookbook](docs/tdlib-cookbook.md), [пакет библиотеки](docs/lib/README.md) |
| Отчёты | [FINAL_REPORT.md](docs/FINAL_REPORT.md), [HANDOFF.md](docs/HANDOFF.md) |

## Установка

1. Получите `api_id` / `api_hash` на https://my.telegram.org (API development tools).
2. Скопируйте `.env.example` в `.env` и заполните `TG_API_ID` и `TG_API_HASH`.
3. Запустите `cargo run` с Rust 1.88 или новее. Если сессии нет, откроется GUI-вход (телефон → код → 2FA).

## Офлайн-проверка

`cargo run -- --mock` запускает оболочку Iced на встроенных фикстурах: без сети, без файла сессии и без учётных данных. Тесты никогда не обращаются к реальному аккаунту.

`cargo run -- --mock --smoke` самостоятельно завершается по таймеру (рецепта `just smoke`); это автоматическая проверка с кодом выхода 0.

`cargo run -- --mem-report` выполняет **безголовую** офлайн-нагрузку и печатает время запуска, загруженный working set и замеры прокрутки только для неё. Это **не** память GUI (нет рендерера и tdjson в этом пути). См. [FINAL_REPORT.md](docs/FINAL_REPORT.md) и словарь метрик в [MEMORY.md](docs/MEMORY.md).

## Прокси (tg-ws-proxy)

`tg-ws-proxy` поднимает только MTProto-слушатель на `127.0.0.1:1443` с секретом `dd`. tg-rs запускает локальный мост SOCKS5→MTProto на `127.0.0.1:1081`.

1. Запустите `tg-ws-proxy` и скопируйте его секрет `dd<hex>`.
2. В `.env` укажите `TG_PROXY_URL=socks5://127.0.0.1:1081`, `TG_MT_PROXY_SECRET=dd<32 hex-символа>` и при необходимости `TG_MT_PROXY_ADDR=127.0.0.1:1443`.
3. Выполните `cargo run -- --login` для существующего сценария создания сессии или запустите GUI обычным образом.

С TDLib (по умолчанию) доступны три маршрута, переключаемые кнопкой **Proxy** на экране входа (Direct / MTProto / SOCKS-мост); переключение переподключает клиент на месте. Приоритет переменных окружения, если кнопка не нажата: задан `TG_PROXY_URL` → SOCKS-мост (устаревший путь, локальный мост на `127.0.0.1:1081`); иначе задан `TG_MT_PROXY_SECRET` → **нативный MTProto-прокси** через TDLib `addProxy`/`ProxyTypeMtproto` напрямую на `TG_MT_PROXY_ADDR` (по умолчанию `127.0.0.1:1443`, например tg-ws-proxy), без моста; иначе прямое соединение (например, через VPN), при котором вызывается `disableProxy`, чтобы прокси из прошлой сессии общего клиента не остался. Принудительный выбор маршрута без соответствующей конфигурации завершается именованной ошибкой (например, «выбран SOCKS-маршрут, но TG_PROXY_URL не задан») вместо тихого отката. Ошибки маршрута видны в ошибке входа, состояния соединения логируются в `td_core::session` при `RUST_LOG=debug`.

Маршруты трафика:

- Direct: `tdjson -> Telegram DC` (по желанию через VPN пользователя).
- Нативный MTProto: `tdjson addProxy(MTProto, TG_MT_PROXY_ADDR) -> tg-ws-proxy -> WSS -> Telegram DC`.
- SOCKS-мост (устаревший): `tdjson -> SOCKS5:1081 -> obfuscated2 -> 127.0.0.1:1443 -> tg-ws-proxy -> WSS -> Telegram DC` (замороженный путь grammers использует тот же мост).

Различение трёх маршрутов вживую остаётся за владельцем (smoke).

## Сборка

- `cargo build` — для закреплённой сборки под Windows не нужен C++-инструментарий: вендорированный `tdlib-rs` 1.4.0 скачивает tdjson 1.8.61 с SHA-256-пином в кэш пользователя (`%LOCALAPPDATA%\tg-rs\td-cache`). См. [vendor/README.md](vendor/README.md), [PORTING.md](PORTING.md) и [TDLIB_RS_REVIEW.md](docs/TDLIB_RS_REVIEW.md).
- `cargo test --all` — офлайн-тесты приложения, вёрстки и протокольных фикстур. Количество тестов здесь не повторяется; текущий прогон записан в [PROGRESS.md](docs/PROGRESS.md).
- `just check` — форматирование, строгий Clippy и тесты.
- Геометрия панелей хранится в `data_dir/tg-rs/config.toml`; удалите файл, чтобы вернуть пресэт Telegram Desktop.

## Память (честная рамка, без абсолютных обещаний)

Важны названия метрик (см. [MEMORY.md](docs/MEMORY.md)): загруженный working set безголового `--mem-report` ≠ Working Set в диспетчере задач ≠ WMI `WorkingSetPrivate`. Ориентировочные записанные значения: безголовый mock `--mem-report` ~13–14 MiB; Working Set release GUI зависит от рендерера (tiny-skia ~110 MB против wgpu ~220–280 MB на машине владельца). Численный бюджет памяти — **≤200 MB Private Working Set** (release GUI, сценарий после прокрутки; решение от 2026-12-12 — см. [MVP.md](docs/MVP.md) и [MEMORY.md](docs/MEMORY.md) §0); абсолютного обещания «малой памяти» сверх этого гейта нет.

## Безопасность

- `.env` и файлы сессии игнорируются git; `envsitter-guard` блокирует доступ агента к ним.
- Pre-commit-hook запускает `gitleaks protect --staged` и отклоняет секреты.
- База TDLib на диске хранится **в открытом виде** (`database_encryption_key = ""`): принятое решение для личного клиента. Защита — учётная запись Windows пользователя на `%APPDATA%\tg-rs\tdlib`.
- Файлы открываются системным плеером только через список разрешённых расширений (`links::is_openable_media_path`); исполняемые файлы и скрипты запрещены полностью.
- Пользовательские ошибки скрывают абсолютные пути (`sanitize_error_text`, аудит A08 закрыт в коде).

## Лицензия

GPL-3.0-or-later (подтверждено владельцем 2026-12-12: сохранить формулировку or-later; портированный код из tdesktop остаётся под своими условиями GPLv3 + исключение OpenSSL, как указано в PORTING/NOTICE). См. [LICENSE](LICENSE), [NOTICE](NOTICE), [PORTING.md](PORTING.md), `assets/icons/NOTICE.md` и [vendor/README.md](vendor/README.md).
