# HANDOFF — tg-rs: полный Telegram-клиент на Rust через TDLib

## 0. Кому и зачем
Этот файл — передача контекста следующему ИИ-агенту (или человеку), который продолжит работу
над tg-rs. Цель владельца (дословно): **«полный тг клиент на расте, со всем его функционалом именно»**.
Репозиторий: `D:\tg_rust`, ветка только `main`, коммиты локальные (не пушить).
Сегодня: 2026-12-09.

## 1. Состояние на момент передачи
Последние коммиты (`git log --oneline -6`):
```
87c4088 fix(td-core): do not await auth request responses; time out sign-in steps
cfe6ae3 fix(td-core): set parameters before the proxy and lower the TDLib log level
33a1f96 feat(startup): make TDLib the default backend
306e94a feat(td-real): send the app markup as TDLib entities
a7d5116 feat(td-real): complete the TDLib backend and wire TG_BACKEND
cc546b9 feat(td-real): forward, react and pin through TDLib
```
Обещание владельца: он сам проверит клиент вживую после исправления входа.

### Что уже сделано
- `crates/td-core`: TDLib-адаптер — `TdClient` (один process-wide `tdjson`, broadcast-фан-аут
  обновлений, фильтр по client id), `AuthStep`, `TdSession` (parameters→phone→code→2FA→ready,
  SOCKS5-прокси, logout), общий клиент на реконнекты, логи уровня 1 (не печатает текст/креды).
- `crates/tg-app/src/td_real.rs`: `TdTg` реализует **весь** `TgClient`: чаты+архив, папки,
  история, отправка/edit/delete/read/typing, поиск, профиль, forward, react, pin/archive,
  media preview, аватары, full photo, send_file, clear_cache, login/logout. Форматированный текст
  идёт туда и обратно через `td_markup` (UTF-16 entity offsets).
- `crates/tg-app/src/td_live.rs`: мост TDLib Update → `LiveEvent` (new/edited/deleted, read,
  reactions, typing, presence, disconnect, завершённые загрузки файлов → MediaReady /
  FullPhotoReady / AvatarReady).
- `crates/tg-app/src/startup.rs`: `TG_BACKEND` — по умолчанию `tdlib`, `grammers` как запасной.
- `crates/tg-ui/src/shell.rs`: оба бэкенда в `worker_stream`, общий `run_worker`.
- grammers/`tg-core` и `RealTg` **оставлены** (запасной путь). Файл сессии SQL **не удалять**
  без явного подтверждения владельца после успешного живого входа через TDLib.

### Три бага, найденных и исправленных по живым логам владельца
1. `addProxy` до `setTdlibParameters` не отвечает → старт висел 60 с. Исправлено: сначала
   `configure`, потом `set_socks5_proxy` (ignore-тест `a_proxy_is_added_after_the_parameters`).
2. TDLib логировал полные JSON-запросы ( vak joints, текст сообщений). Выставлен
   `set_log_verbosity_level(1)` — только ошибки.
3. `setAuthenticationPhoneNumber` / `checkAuthenticationCode` / `checkAuthenticationPassword`
   ждали ответа, а TDLib сообщает состояние апдейтом → при недоступном прокси вечный «Please wait».
   Исправлено: fire-and-forget запросы + 30-секундный таймаут на ожидание следующего шага.

### Верификация
`cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings`,
`cargo test --all` — зелёные, **296 тестов** (3 TDLib теста `#[ignore]`, требуют реального tdjson).
`gitleaks protect --staged` — чисто перед каждым коммитом.

## 2. Запреты и правила (из AGENTS.md — обязательно соблюдать)
- Не читать `.env*` и реальные файлы сессий; креды только из env в рантайме.
- Не использовать реальный Telegram-аккаунт в автотестах. Только `--mock` для烟雾.
- `unwrap/expect/panic/todo/unimplemented` — только в тестах, не в runtime-коде.
- `reference/` read-only. GPLv3,порты цитируют upstream путь и функцию в PORTING.md.
- Feature gate: не начинать новую фичу, пока открыт High в `docs/AUDIT.md` (если владелец не
  пометил deferred). Владелец сам выбирает следующий слайс из `docs/BACKLOG.md`.
- Слайсы, затрагивающие td-core/tg-core/сессию/апдейты — «risky»: после тестов остановиться и
  ждать ревью диффа владельцем.
- Тест первой логики перед реализацией; каждый новый модуль — doc comment и минимум 1 тест;
  файлы ~150 строк; evidence в `docs/PROGRESS.md`, trade-offs в `docs/decisions/DECISIONS.md`.
- Коммиты: одна строка subject, без assistant-трейлеров, только локально.

## 3. Что делать дальше (по приоритету)
1. **Дождаться живого теста владельца** (вход +79… → код → 2FA, прокси, переписка). Если
   «Please wait» всё ещё висит — смотреть, приходит ли `updateAuthorizationState` после
   `setAuthenticationPhoneNumber`; проверить, что SOCKS5 на `127.0.0.1:1081` реально работает
   (в логах TDLib было `Create new transparent proxy connection Socks5 [127.0.0.1:9]` и
   `Failed to connect` — если прокси мертв, вход不可能). Не трогать реальный аккаунт в автотестах.
2. Если вход прошёл: проверить папки, медиа/аватары, реакции, отправку файлов, выход/реконнект.
3. Заменить grammers дефолтным TDLib везде и удалить `tg-core`/`RealTg`/`SqliteSession`-код
   (только после явного «ок» владельца);ไฟл сессии SQL на диске не удалять без подтверждения.
4. Поднять dependence `tdlib-rs`/`tdjson`, чтобы подтянуть новые API-фичи TDLib (как у tdesktop
   v7.5.2) — код при этом почти не меняется.
5. Измерить RSS/стартап против бюджетаrelease; записать в PROGRESS.

## 4. Ссылки, которые дал владелец, и что они значат
- `https://github.com/telegramdesktop/tdesktop/releases/tag/v7.5.2` — официальный C++ клиент,
  v7.5.2 от 08.12.2026: новости-каналы по папкам, скрытие каналов из For You, автоперевод
  For You, отдельное окно новостей, крашфиксы. Это референс функционала, не код.
- `https://github.com/flathub/org.telegram.desktop/pull/1136` — Includes debug symbols for Rust
  code в Flatpak (упаковка, к нам отношения не имеет).
- `https://github.com/telegramdesktop/tdesktop` — репозиторий tdesktop.
- `https://github.com/telegramdesktop/tdesktop/pkgs/container/tdesktop%2Fcentos_env` — сборочный
  контейнер Linux-билдов.
- `https://xingchiapi.com/dashboard` — сторонний AI API-гейвей (релей), баланс $1600. Правила
  безопасности: ключи только в env/.env, отдельный ключ на инструмент, лимиты расходов; сессии
  и kredы NEVER в промпты; логи кидать только санитизированными; TDLib логи у нас уровня 1.

## 5. Большой промт для следующего ИИ (скопировать целиком)

```
You are continuing work on D:\tg_rust, tg-rs — a keyboard-first native Telegram client for
Windows being fully migrated from grammers to TDLib. The owner's explicit goal: a COMPLETE
Telegram client in Rust with all functionality, not a shell/demo. Work on branch `main` only,
commits local (never push). Today is 2026-12-09. Read AGENTS.md and
docs/ARCHITECTURE.md before any change; each crate has its own AGENTS.md map.

=== HARD RULES ===
- Never read `.env*`, real session files, or log secrets. Credentials come from runtime env only.
- Never use a real Telegram account in automated tests. Only `--mock` smoke is allowed.
- No unwrap/expect/panic/todo/unimplemented in runtime code (tests are fine). Return errors.
- Tests first for each new logic. Every new module: doc comment + at least one test; files ~150 lines.
- Run cargo fmt --all, cargo fmt --all -- --check, cargo clippy --all-targets --all-features
  -- -D warnings, cargo test --all before every commit; gitleaks protect --staged after staging.
- Feature gate: no new slice while any High finding in docs/AUDIT.md is open unless deferred by owner.
- The owner picks the next slice from docs/BACKLOG.md. Slices touching td-core/tg-core/session/
  update stream are RISKY: stop after tests and wait for owner diff review.
- Keep `reference/` read-only. GPLv3; cite upstream path/function in PORTING.md for ports.
- Record stage evidence in docs/PROGRESS.md and trade-offs in docs/decisions/DECISIONS.md;
  mark live checks Manual-pending. Commits: one plain subject line, no assistant trailers.
- Do NOT delete the SQL auth session file or the grammers code until the owner confirms TDLib
  login works live. grammers stays as TG_BACKEND=grammers fallback.

=== WHAT EXISTS ===
- crates/layout-core: pure wrapping/bubble/date helpers, no deps.
- crates/tg-core: grammers adapter + SqliteSession + SOCKS5→obfuscated2 proxy bridge + utils.
- crates/td-core: TDLib adapter. `TdClient` = process-wide tdjson client with a global receive
  thread and a per-client-id broadcast of Updates. `TdSession` drives authorization:
  WaitTdlibParameters→configure→(optional addProxy)→phone→code→password→Ready; auth request
  responses are NOT awaited (TDLib reports state as Update); log verbosity is 1 (no message text
  or credentials in logs). One shared client is reused across reconnects; after logout it resets.
- crates/tg-app: State/Worker/Delta/MockTg and two real adapters.
  - `td_real.rs`: `TdTg: TgClient` covers chats (incl. archive), folders, history, send/edit/
    delete/read/typing, global+chat search, profile, forward, react (toggle), pin/archive,
    media previews, avatars, full photo, file upload, clear_cache, login/logout. Outgoing text
    is converted from the app's inline markup into TDLib FormattedText entities; incoming
    entities are projected to the markup by `td_markup.rs`.
  - `td_live.rs`: LiveBridge maps TDLib Updates to app LiveEvents (NewMessage, Edited, Deleted,
    Read, Reactions, Typing, Presence, Disconnected, MediaReady, FullPhotoReady/Failed, AvatarReady)
    via a pending-download map keyed by TDLib file id.
  - `startup.rs`: `TG_BACKEND=tdlib` (default) or `grammers`; safe banner shows mode/backend/
    session presence, never credentials.
- crates/tg-ui: Iced 0.14 shell; `worker_stream` constructs either RealTg (grammers) or TdTg
  (TDLib) based on startup backend, drives sign-in via the adapter's TgClient methods.
- tdlib-rs 1.4.0 with downloaded tdjson 1.8.61; no C++ toolchain needed on Windows x86_64.

=== RECENT FIXES FROM LIVE LOGS ===
- TDLib does not answer addProxy before setTdlibParameters — configure first, then proxy.
- Auth requests (setAuthenticationPhoneNumber/checkAuthenticationCode/checkAuthenticationPassword)
  must be fire-and-forget; wait for the Update with a 30s timeout, else UI hangs on "Please wait".
- TDLib log verbosity set to 1 so full request JSON (message text, credentials) is not printed.
- Verified with ignored real-tdjson tests: a_proxy_is_added_after_the_parameters,
  a_session_moves_from_parameters_to_the_phone_step. Full suite: 296 tests, fmt/clippy clean.

=== IMMEDIATE TASK ===
The owner entered phone +79... and the UI stayed on "Please wait" for minutes; that specific hang
was just fixed in commits 87c4088/cfe6ae3. Ask the owner to re-run `cargo run` and report whether
the code prompt appears. If it still hangs:
1. Capture whether updateAuthorizationState arrives after setAuthenticationPhoneNumber (TDLib
   logs are now level 1, so ask the owner for a targeted log at level 2 with secrets redacted by
   them, NOT by you).
2. Verify the SOCKS5 proxy at 127.0.0.1:1081 actually works; TDLib logs showed a proxy connection
   attempt to 127.0.0.1:9 in a test. A dead proxy makes Telegram unreachable and login impossible.
3. Never commit or echo real phone/code/password/session data.
Then, after the owner confirms live login: test dialogs, folders, media/avatars, reactions, file
upload, logout/reconnect. Only then propose removing grammers/tg-core/SqliteSession code — and
only after explicit owner approval; never delete the SQL session file from disk.

=== REFERENCE LINKS THE OWNER GAVE ===
- tdesktop v7.5.2 (08 Dec 2026): news channels by folders, hide channels from For You, auto
  translate For You posts, separate News window, crash fixes — functional reference only.
- flathub PR #1136: debug symbols for Rust code in Flatpak packaging — irrelevant to our code.
- telegramdesktop/tdesktop repo and its centos_env container — their build infrastructure.
- xingchiapi.com dashboard: a third-party AI API relay with $1600 balance. Do NOT send any
  secrets, session files, api_hash, or raw logs to any such relay. Keys in env only.

Report progress concisely in Russian (the owner speaks Russian). Keep commits local on main.
```

## 6. Ответ владельцу про безопасность (для памяти)
Ключи — только env/.env, отдельный ключ на инструмент, лимиты; сессии = доступ к аккаунту, не
коммитить и не пересылать; логи — только санитизированные, TDLib у нас уже уровня 1; в
сторонний AI-релей никогда не кидать .env, сессии и креды.
