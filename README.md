# tg-rs

Lightweight native Telegram client in Rust. Keyboard-first, low memory.

## Status
Pre-alpha scaffold. No protocol functionality yet: all Telegram calls are
`todo!()` stubs. See ARCHITECTURE.md for the MVP plan and AGENTS.md for the
agent conventions and security invariants.

## Setup
1. Get `api_id` / `api_hash` from https://my.telegram.org (API development tools).
2. Copy `.env.example` to `.env` and fill in `TG_API_ID` and `TG_API_HASH`.
3. Run `just run` (requires Rust 1.75+ and `just`).

## Build
- `cargo build` — no C++ toolchain needed.
- `cargo test --all` — runs the scaffold smoke tests.

## Security
- `.env` and session files are gitignored; `envsitter-guard` blocks agent access.
- A pre-commit hook runs `gitleaks protect --staged` and rejects secrets.
- Run `gitleaks git .` before pushing anywhere.

## License
Dual-licensed under MIT OR Apache-2.0.
