# tg-rs

Lightweight native Telegram client in Rust. Keyboard-first, low memory.

## Status

Phase A replaces the Slint UI and app layer with **Iced 0.14**. The proven
grammers protocol adapter, SQLite session and SOCKS5→MTProto proxy bridge are
preserved. See [FEATURES.md](docs/FEATURES.md) for Auto / Manual-pending
verification, [MVP.md](docs/MVP.md) for the release acceptance criteria, and
[ROADMAP.md](docs/ROADMAP.md) for phases A/B/C.

## Setup

1. Get `api_id` / `api_hash` from https://my.telegram.org (API development tools).
2. Copy `.env.example` to `.env` and fill in `TG_API_ID` and `TG_API_HASH`.
3. Run `cargo run` with Rust 1.88 or later. The GUI login flow (phone → code →
   2FA) is used when no session exists.

## Offline smoke

`cargo run -- --mock` starts the Iced shell against in-process fixtures: no
network, no session file and no credentials. It is the only automated smoke
mode; the real account is never contacted by tests.

`cargo run -- --mem-report` runs the offline workload and prints startup,
working-set and scroll timings. See [FINAL_REPORT.md](docs/FINAL_REPORT.md).

## Proxy (tg-ws-proxy)

`tg-ws-proxy` exposes only an MTProto listener on `127.0.0.1:1443` with a `dd`
secret. tg-rs starts a local SOCKS5-to-MTProto bridge on `127.0.0.1:1081`.

1. Start `tg-ws-proxy` and copy its `dd<hex>` secret.
2. In `.env` set `TG_PROXY_URL=socks5://127.0.0.1:1081`,
   `TG_MT_PROXY_SECRET=dd<32 hex chars>` and optionally
   `TG_MT_PROXY_ADDR=127.0.0.1:1443`.
3. Run `cargo run -- --login` for an existing session-creation flow, or start
   the GUI normally.

Traffic: `grammers -> SOCKS5:1081 -> obfuscated2 -> 127.0.0.1:1443 ->
tg-ws-proxy -> WSS -> Telegram DC`. Unset `TG_MT_PROXY_SECRET` to connect
directly.

With the TDLib backend there are three routes, switchable with the
**Proxy** button on the login screen (Direct / MTProto / SOCKS bridge);
switching reconnects in place. Environment precedence when no button was
pressed: `TG_PROXY_URL` set → SOCKS bridge route; else
`TG_MT_PROXY_SECRET` set → native MTProto proxy to
`TG_MT_PROXY_ADDR` (default `127.0.0.1:1443`), no bridge; else direct
connection (for example through a VPN). Route failures are named in the
login error (`Proxy at … is unreachable`) and connection states are
logged at `td_core::session` under `RUST_LOG=debug`.

## Build

- `cargo build` — no C++ toolchain needed.
- `cargo test --all` — offline app, layout and protocol-fixture tests.
- `just check` — format, strict Clippy and tests.
- Panel geometry lives in `data_dir/tg-rs/config.toml`; delete it to restore the
  Telegram Desktop preset.

## Security

- `.env` and session files are gitignored; `envsitter-guard` blocks agent access.
- A pre-commit hook runs `gitleaks protect --staged` and rejects secrets.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE), [NOTICE](NOTICE),
[PORTING.md](PORTING.md) and `assets/icons/NOTICE.md`.
