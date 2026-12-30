![tg-rs — Native Telegram client for Windows](docs/images/tg-rs.svg)

<p align="center">
  <a href="#quick-start"><b>Quick start</b></a> &nbsp;·&nbsp;
  <a href="#русская-версия"><b>Русская версия</b></a> &nbsp;·&nbsp;
  <a href="docs/FEATURE_PARITY.md">Feature comparison</a> &nbsp;·&nbsp;
  <a href="docs/ROADMAP.md#product-direction">Roadmap</a> &nbsp;·&nbsp;
  <a href="#documentation">Docs</a> &nbsp;·&nbsp;
  <a href="docs/history/README.md">Archive</a>
</p>

> 🦀🦀🚀ВЕСЬ ВАШ КОД ГОВНО🤬🦀СТАРЫЙ ГОВНОКОД🌋🚀🦞НУЖНО ПЕРЕПИСАТЬ 🦞НА РАСТ🦀❤️😍НА РАСТ ПЕРЕПИШИ🦀🦀НА РАСТ ПЕРЕПИШИ СУКА😡🦀🚀МНЕ НУЖЕН 🦀🦀БЛЕЙЗИНГЛИ ФАСТ🚀🦀БЕЗОПАСНЫЙ РАСТ КОД😍❤️🚀🦀ВСЕ ВАШИ ЯЗЫКИ СТАРОЕ🤬💩ГОВНО🦀 🦀ПЕРЕПИШИТЕ НА РАСТ

**tg-rs** is an independent, unofficial Telegram client for **Windows x64**. It pairs a native Rust and Iced interface with TDLib. You can explore the client without signing in, using the same interface with built-in sample chats.

![Dark theme in the offline demo: a Design Team chat with a poll, a checklist and a link preview](docs/images/design-team.png)

<p align="center"><sub>Design Team · Dark theme · Built-in demo data</sub></p>

## What you can do

| | Available in the development build |
| :--- | :--- |
| **Find a conversation** | Organize chats into folders, archive or pin a chat, search across messages and jump to a result. |
| **Write and reply** | Keep drafts, edit messages, reply, react, forward to multiple chats and retry a failed send. |
| **Work with a group** | Jump to a pinned message, vote in a poll and check off tasks in a shared checklist. |
| **Share media** | Send documents and stickers, zoom into photos and open supported downloads in a system app. |
| **Make it yours** | Switch between dark and light themes, adjust text size, mute chats and manage proxies. |

**Development status:** one account at a time. Stickers use static previews with an emoji or text fallback. Voice notes and videos open externally. In-app playback, calls and multi-account support are still planned. See the [Desktop comparison](docs/FEATURE_PARITY.md) for gaps and the [verification matrix](docs/FEATURES.md) for test coverage.

**Graphics:** Open **Settings → Performance** to see the active renderer and adapter. Select **wgpu** to choose Auto, Vulkan, DirectX 12 or OpenGL. On Windows, API Auto uses DirectX 12. Restart the client to apply changes. Demo changes are temporary. [Linux verification](docs/MVP.md#linux-graphics) is pending.

## Quick start

Install [Git](https://git-scm.com/downloads/win) and [Rust 1.88 or newer](https://rustup.rs/) with the Windows x64 MSVC toolchain. If prompted by rustup, install the Visual Studio C++ build tools and Windows SDK.

### Try the demo

Run in PowerShell. The first build downloads dependencies and a [checksum-pinned TDLib binary](docs/TDLIB_RS_VENDOR.md). The demo uses local fixtures and never connects to Telegram.

```powershell
git clone https://github.com/ZAMWIN/secret.git tg-rs
cd tg-rs
cargo run --locked -j 2 -- --mock
```

You can also select **Demo account (Mock)** on the sign-in screen. It opens the same offline demo in a separate process and closes the sign-in window. Open **Design Team** to try the poll and checklist shown above.

### Sign in

1. Get your own `api_id` and `api_hash` from [Telegram API development tools](https://my.telegram.org/apps).
2. In the project root, copy `.env.example` to `.env` **only if you do not already have one**. Set `TG_API_ID` and `TG_API_HASH` locally.
3. Run `cargo run --locked -j 2`. Sign in with a QR code or your phone number, verification code and two-step password if enabled.

> [!WARNING]
> **Local data is sensitive.** The TDLib database is stored without application-level encryption. Protect your Windows account. Keep `.env`, session files and the TDLib data directory private. Never include them in commits or bug reports.

<details>
<summary><b>Connection and proxy settings</b></summary>

Before signing in, choose **Proxy → Add proxy**, select MTProto, SOCKS5 or HTTP, enter the server details and click **Save**. This enables the proxy immediately. **Close** returns to sign-in. The same controls are under **Settings → Advanced → Proxy** after sign-in. Direct connections and the Windows system proxy are also available.

The editor becomes available once TDLib starts. If startup fails, **Proxy** offers a choice of retry routes. Once the editor is available, these routes move to the **⋮** menu.

In environment mode, an explicit login-screen choice takes precedence. Otherwise the first applicable route wins:

| Route | Configuration |
| --- | --- |
| SOCKS5 | `TG_PROXY_URL` contains a valid SOCKS5 URL. |
| Native MTProto | `TG_MT_PROXY_SECRET` is set. `TG_MT_PROXY_ADDR` specifies the listener. |
| Direct | Neither proxy is configured. TDLib disables any previous proxy. |

For a local `tg-ws-proxy` listener, set `TG_MT_PROXY_ADDR` to its address and `TG_MT_PROXY_SECRET` to its `dd` secret. Leave `TG_PROXY_URL` unset for native MTProto. To use the local SOCKS5 bridge instead, also set `TG_PROXY_URL` to `socks5://127.0.0.1:1081`. The default MTProto listener is `127.0.0.1:1443`. Keep the actual secret local.

</details>

<details>
<summary><b>Rendering, storage and diagnostics</b></summary>

- **Rendering:** Renderer Auto uses tiny-skia. If the saved wgpu choice fails to initialize, the client tries tiny-skia and explains why in Performance. `ICED_BACKEND` bypasses saved graphics settings. Use `wgpu,tiny-skia` to keep software fallback. `WGPU_BACKEND` overrides the [API choice](docs/ROADMAP.md#graphics-api-selection).
- **Startup:** `TG_RS_START_MINIMIZED=1` minimizes the window after login. TDLib is the default backend. The legacy `TG_BACKEND=grammers` fallback is [frozen](docs/adr/0010-tdlib-sole-backend.md).
- **Storage:** [Cache cleanup](docs/STORAGE.md) has age and file-type exemptions. The configured size is a cleanup target. Panel layout is stored in `config.toml` in the application's data directory.
- **Memory:** the [release target](docs/MVP.md#3-usability-and-resource-budgets) is ≤200 MB Private Working Set after scrolling in the Windows release GUI with TDLib and tiny-skia. The owner measurement is pending. `cargo run --locked -j 2 -- --mem-report` measures a separate headless workload. See [measurement scenarios](docs/MEMORY.md).

</details>

<details>
<summary><b>Build and test</b></summary>

```powershell
cargo build --locked -j 2
cargo fmt --all -- --check
cargo clippy --locked -j 2 --all-targets --all-features -- -D warnings
cargo test --locked --all -j 2
cargo run --locked -j 2 -- --mock --smoke
```

The smoke test opens the demo and exits automatically. Keep real-account checks manual. To report a problem, include the build commit, renderer, steps to reproduce and whether it happens in `--mock`. Remove personal data from screenshots and logs.

</details>

## Documentation

| What are you looking for? | Start here |
| --- | --- |
| Features and gaps | [Telegram Desktop comparison](docs/FEATURE_PARITY.md) · [Test coverage](docs/FEATURES.md) |
| Upcoming releases | [Roadmap](docs/ROADMAP.md#product-direction) · [Work queue](docs/BACKLOG.md) · [Release criteria](docs/MVP.md) |
| How the client works | [Architecture](docs/ARCHITECTURE.md) · [TDLib calls](docs/tdlib-cookbook.md) · [Memory](docs/MEMORY.md) · [Cache](docs/STORAGE.md) |
| Development | [Contributor guide](AGENTS.md) · [Decisions](docs/adr/README.md) · [Test runs and owner reports](docs/PROGRESS.md) |

Browse the [full documentation index](docs/INDEX.md) or visit the [project archive](docs/history/README.md) for earlier designs, investigations and retired checklists.

## Русская версия

**tg-rs** — независимый неофициальный клиент Telegram для Windows x64. Интерфейс написан на Rust с помощью Iced, за связь с Telegram отвечает TDLib. Клиент можно попробовать без аккаунта.

### Запуск демоверсии

Установите [Git](https://git-scm.com/downloads/win) и [Rust 1.88 или новее](https://rustup.rs/) для Windows x64 MSVC. Если установщик предложит поставить инструменты сборки Visual Studio и Windows SDK, выберите их. Затем откройте PowerShell:

```powershell
git clone https://github.com/ZAMWIN/secret.git tg-rs
cd tg-rs
cargo run --locked -j 2 -- --mock
```

При первой сборке загрузятся зависимости и готовая библиотека TDLib. В режиме `--mock` клиент работает на тестовых данных без подключения к Telegram. Этот же режим можно открыть кнопкой **Demo account (Mock)** на экране входа. Демо запустится в отдельном процессе, а окно входа закроется. Откройте **Design Team**, чтобы попробовать опрос и список задач со скриншота.

### Вход в Telegram

1. Получите `api_id` и `api_hash` в разделе [API development tools](https://my.telegram.org/apps).
2. Если в корне проекта ещё нет `.env`, создайте его из `.env.example`. Заполните `TG_API_ID` и `TG_API_HASH`.
3. Запустите `cargo run --locked -j 2`. Войдите по QR-коду или по номеру телефона. При необходимости введите пароль двухэтапной аутентификации.

> [!WARNING]
> Приложение хранит базу TDLib без дополнительного шифрования. Защитите свою учётную запись Windows. Не публикуйте `.env`, файлы сессий и каталог данных TDLib.

### Возможности и ограничения

Сейчас можно переписываться, искать сообщения, управлять папками, отправлять документы и стикеры, голосовать в опросах и отмечать задачи. Есть светлая и тёмная темы, настройки прокси и уведомления в трее.

Поддерживается один аккаунт. Стикеры отображаются статично, а при отсутствии картинки виден эмодзи или подпись. Голосовые и видео открываются во внешнем приложении. Встроенное воспроизведение, звонки и несколько аккаунтов входят в [план развития](docs/ROADMAP.md#product-direction).

**Графика:** в **Settings → Performance** видны активный рендерер и адаптер. Выберите **wgpu**, чтобы указать API: Auto, Vulkan, DirectX 12 или OpenGL. На Windows режим Auto для API выбирает DirectX 12. Изменения применятся после перезапуска. В демоверсии они не сохраняются. [Проверка на Linux](docs/MVP.md#linux-graphics) ещё предстоит.

<details>
<summary><b>Прокси, отрисовка и диагностика</b></summary>

- **Прокси:** на экране входа нажмите **Proxy → Add proxy**, выберите MTProto, SOCKS5 или HTTP, введите данные сервера и нажмите **Save**. Прокси включится сразу. Кнопка **Close** вернёт к входу. Доступны также прямое соединение и системный прокси Windows. После входа те же настройки находятся в **Settings → Advanced → Proxy**.
- **Если TDLib не запустилась:** в **Proxy** выберите маршрут для повторного подключения. Когда TDLib запустится, появится редактор, а выбор маршрута для переподключения переместится в меню **⋮**.
- **Локальный tg-ws-proxy:** укажите адрес в `TG_MT_PROXY_ADDR` и секрет в `TG_MT_PROXY_SECRET`. Для прямого подключения через MTProto оставьте `TG_PROXY_URL` пустым. Для локального моста SOCKS5 задайте `TG_PROXY_URL=socks5://127.0.0.1:1081`.
- **Отрисовка:** режим Auto для рендерера выбирает tiny-skia. Если wgpu с сохранёнными настройками не запустится, клиент попробует tiny-skia и укажет причину в Performance. `ICED_BACKEND` имеет приоритет над сохранёнными настройками графики. Значение `wgpu,tiny-skia` сохраняет возможность перейти на программную отрисовку при ошибке. `WGPU_BACKEND` задаёт [графический API](docs/ROADMAP.md#graphics-api-selection).
- **Память:** цель — до 200 МБ Private Working Set после прокрутки в окне release-сборки с TDLib и tiny-skia. Замер ещё предстоит. `--mem-report` запускает отдельный тест без графического интерфейса. [Методика замеров](docs/MEMORY.md).

</details>

### Документация

| Что вас интересует? | С чего начать |
| --- | --- |
| Возможности и ограничения | [Сравнение с Telegram Desktop](docs/FEATURE_PARITY.md) · [Проверенные функции](docs/FEATURES.md) |
| Планы по версиям | [План развития](docs/ROADMAP.md#product-direction) · [Очередь задач](docs/BACKLOG.md) · [Критерии выпуска](docs/MVP.md) |
| Как устроен клиент | [Архитектура](docs/ARCHITECTURE.md) · [Вызовы TDLib](docs/tdlib-cookbook.md) · [Память](docs/MEMORY.md) · [Кэш](docs/STORAGE.md) |
| Разработка | [Правила работы](AGENTS.md) · [Технические решения](docs/adr/README.md) · [Журнал проверок](docs/PROGRESS.md) |

В [полном оглавлении](docs/INDEX.md) собрана актуальная документация. В [архиве проекта](docs/history/README.md) — ранние решения, отчёты и старые списки проверок.

## License · Лицензия

[GPL-3.0-or-later](LICENSE). Code derived from Telegram Desktop retains its original GPLv3 and OpenSSL exception terms. See [NOTICE](NOTICE), [porting credits](PORTING.md), [icon credits](assets/icons/NOTICE.md), [Desktop icons](assets/icons-td/NOTICE.md) and [vendored libraries](vendor/README.md).
