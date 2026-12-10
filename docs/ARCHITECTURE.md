# Architecture

## Workspace

| Crate | Responsibility |
| --- | --- |
| `crates/layout-core` | Pure wrapping, bubble geometry and dialog/bubble date labels. No dependencies. |
| `crates/tg-core` | grammers adapter, `SqliteSession`, update stream, proxy bridge, pure text/date helpers. |
| `crates/td-core` | TDLib transport: the `tdjson` client, update fan-out and sign-in driver (ADR 0009). Protocol mapping lives with the adapter in `tg-app`. |
| `crates/tg-app` | `UserAction`, `Delta`, `State`, `TgClient`, `MockTg`, single-writer `Worker`, persistence. |
| `crates/tg-ui` | Iced shell: theme tokens, rail, sidebar, chat feed, composer, subscription bridge. |
| root `tg-rs` | Thin binary wrapper around `tg_ui::shell::run()`; Slint legacy removed at S12. |

## Desktop data flow

During the TDLib migration, `crates/td-core` owns the protocol connection
and sign-in (ADR 0009) while `crates/tg-core` remains behind a switch until
the adapter reaches parity. The TDLib protocol calls and update translation
live in the `tg-app` adapter (`td_real`/`td_live`/`td_markup`); this is
asymmetric with the grammers path, where plain `*Info` snapshots come from
`tg-core`, but the seam for Worker/UI is the same `TgClient` trait.

1. An Iced view emits a `UserAction` into an unbounded Tokio channel. The
   `Subscription::run` bridge forwards it to the worker (ADR 0005).
2. `Worker::run` owns the only mutable `State`. A biased `tokio::select!`
   drains queued actions before `LiveEvent`s from the protocol stream; no lock
   is held across an await.
3. Each change becomes an immutable `Delta`. The shell applies it to its own
   `State` clone and re-renders. Lists receive row-level deltas, not full model
   replacements.
4. The real adapter translates TL objects into plain snapshots and keeps
   `stream_updates`, pts/qts/seq persistence, SRP and the proxy bridge inside
   `tg-core`. For TDLib, `TdTg` in `tg-app` does the same translation over
   the `td-core` transport. The mock adapter performs the same trait with
   in-process data.

## Persistence and constraints

- SQLite session, authentication, peer access and update counters stay with
  grammers. Never store preferences in the session file.
- JSON settings, drafts and window geometry use same-directory temporary files
  and atomic replacement under `dirs::data_dir()/tg-rs/`. Panel geometry is a
  separate TOML file (`config.toml`), defaulting to the tdesktop preset.
- The open history holds at most 500 rows; the sidebar caches at most 1,000
  dialogs; the disk media cache is bounded to 200 MiB including in-flight
  reservations. Decoded images are bounded by size class and row caps.
- Automated tests use fixtures or the in-process mock only. Live account
  checks are Manual-pending in [MANUAL_TESTS.md](MANUAL_TESTS.md).

## Unsafe code

The workspace's unsafe blocks are Windows-gated and currently live in
[`links.rs`](../crates/tg-ui/src/links.rs),
[`mem.rs`](../crates/tg-ui/src/mem.rs), and
[`taskbar.rs`](../crates/tg-ui/src/taskbar.rs). Every unsafe block needs a
`// SAFETY:` comment explaining why the call's requirements are met.

OWNER DECISION: Consolidate these calls into a single `windows` module later?
