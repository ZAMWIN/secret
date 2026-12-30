# tg-app

## Responsibility
Application state, user actions, worker, client boundary, persistence, and mock adapter.

## Real modules
- `src/lib.rs`
- `src/action.rs`
- `src/client.rs`
- `src/delta.rs`
- `src/emoji.rs`
- `src/layout_config.rs`
- `src/mock.rs`
- `src/model.rs`
- `src/paste.rs` — clipboard photo validation, bounded previews and temporary upload ownership.
- `src/persist.rs`
- `src/proxy.rs` — route selection, recovery policy and Windows system proxy lookup.
- `src/reads.rs`
- `src/real.rs`
- `src/search.rs`
- `src/startup.rs`
- `src/state.rs`
- `src/state/previews.rs` — byte budget and recency of decoded feed images across chats.
- `src/td_live.rs`
- `src/td_real.rs`
- `src/text.rs`
- `src/worker.rs`
- `src/worker/outgoing.rs` — reconcile optimistic sends with history and live copies before publishing feed deltas.
- `src/worker/storage.rs` — serialize cache estimates, scheduled cleanup and manual clears; `storage/tests.rs` uses a synthetic clock.

## Where new code goes
- User intents and protocol boundary: `src/action.rs` and `src/client.rs`.
- State transitions and emitted snapshots: `src/worker.rs`, `src/state.rs`, and `src/delta.rs`.
- Real/mock adapters: `src/real.rs`, `src/td_real.rs`, `src/td_live.rs` and `src/mock.rs`.
- Persistence and configuration: `src/persist.rs` and `src/layout_config.rs`.

## Invariants
- `Worker` is the only writer of canonical `State`; it emits `Delta` snapshots ([../../AGENTS.md](../../AGENTS.md), Architecture).
- Actions are prioritized over live events; do not hold locks across awaits ([../../docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md), Desktop data flow).
- Exercise app workflows with `MockTg`; automated checks do not use live accounts ([../../AGENTS.md](../../AGENTS.md), Architecture and Verification and security).
- `tdlib_rs` is allowed only in `td_real.rs`, `td_live.rs` and `td_markup.rs` (including their tests) plus `Cargo.toml`; finding it elsewhere is a review finding. The protocol seam is `TgClient`/`LiveEvent`, not crate placement (ADR 0009 deviation note).

## Leave alone
- Keep protocol implementation in `tg-core`; do not put Iced types in this crate.
- Keep history, dialog, and media bounds in line with [../../docs/MVP.md](../../docs/MVP.md) (resource budgets).
- Preserve atomic JSON persistence and keep preferences out of the Telegram session ([../../AGENTS.md](../../AGENTS.md), Architecture).

## How to test this crate
`cargo test -p tg-app`
