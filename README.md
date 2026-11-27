# tg-rs

Lightweight native Telegram client in Rust. Keyboard-first, low memory.

## Status
Native Slint desktop client with Telegram sign-in, persisted sessions, dialog
and history pagination, and live updates. See [the feature matrix](docs/FEATURES.md)
for the current verification status and [the roadmap](docs/ROADMAP.md) for the
remaining work.

## Setup
1. Get `api_id` / `api_hash` from https://my.telegram.org (API development tools).
2. Copy `.env.example` to `.env` and fill in `TG_API_ID` and `TG_API_HASH`.
3. Run `cargo run` with Rust 1.95 or later.

## Proxy (tg-ws-proxy)

`tg-ws-proxy` (the Flowseal Python build, v1.10) exposes only an **MTProto**
listener on `127.0.0.1:1443` with a `dd` secret; it has no SOCKS5 listener.
grammers-client cannot speak that handshake by itself, so tg-rs starts a tiny
local SOCKS5-to-MTProto bridge on `127.0.0.1:1081` in the background.

1. Start `tg-ws-proxy` and copy the `dd<hex>` secret from its startup log.
2. In `.env`, set:
   - `TG_PROXY_URL=socks5://127.0.0.1:1081`
   - `TG_MT_PROXY_SECRET=dd<your 32 hex chars>` (the `dd` prefix is optional)
   - `TG_MT_PROXY_ADDR=127.0.0.1:1443` (only if your proxy uses another port)
3. Run `cargo run -- --login`.

Traffic path: `grammers -> SOCKS5:1081 -> obfuscated2 handshake -> 127.0.0.1:1443
-> tg-ws-proxy -> WSS -> Telegram DC`. The DC id is taken from the SOCKS5
destination IP (known Telegram DC addresses are mapped; unknown ones use DC 2).
Unset `TG_MT_PROXY_SECRET` to connect to Telegram directly.

## Build
- `cargo build` — no C++ toolchain needed.
- `cargo test --all` — runs the application, protocol-fixture, and headless UI tests.
- `cargo run -- --mem-report` — runs an offline Slint workload and prints startup,
  working-set and scroll timings. See [FINAL_REPORT.md](FINAL_REPORT.md) for the
  results and [MANUAL_TESTS.md](MANUAL_TESTS.md) for the Windows smoke checklist.

## Security
- `.env` and session files are gitignored; `envsitter-guard` blocks agent access.
- A pre-commit hook runs `gitleaks protect --staged` and rejects secrets.
- Run `gitleaks git .` before pushing anywhere.

## License
GPL-3.0-or-later. See [LICENSE](LICENSE), [NOTICE](NOTICE), and
[PORTING.md](PORTING.md) for upstream attribution.
