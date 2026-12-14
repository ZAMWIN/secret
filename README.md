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
