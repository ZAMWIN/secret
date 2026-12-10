# Roadmap

The single source of truth for readiness is [MVP.md](MVP.md): named releases
v0.1 (daily driver), v0.2 (media) and v0.3 and later, with their gates. This
file records slice history and item sources. Work is ordered by
[BACKLOG.md](BACKLOG.md), not by this file.

## Protocol decision (2026-12-08)

The owner chose TDLib as the protocol layer (ADR 0009), reached from Rust
through `tdlib-rs` in `crates/td-core`. grammers stays behind a switch until the
TDLib adapter reaches parity, then it is retired. The interface stays
English-only for now.

Live checks are done by the owner by running the client. Results and the
`Manual-pending` lines are recorded in [PROGRESS.md](PROGRESS.md), not in a
separate checklist. Automated gates remain
`cargo fmt --all -- --check`, strict Clippy, `cargo test --all` and rustdoc.

## Phase A — native Iced client (current)

| Stage | Slice | Exit criterion |
| --- | --- | --- |
| S0 | Foundation | Iced 0.14 pin, `slint-version` archive, GPLv3, skills/icons, regenerated docs and ADRs |
| S1 | Layout core + harness | Hidden harness green; workspace scaffold; layout-core extracted |
| S2 | App core v2 | Single-writer Worker, MockTg, action priority, optimistic send, `--mock` |
| S3 | Iced shell | Dark tokens, rail/icons, sidebar D1–D7, header, statuses, window/config persistence |
| S4 | Feed | Virtualisation, height cache, bubbles/entities/grouping/dates, anchored paging, 10k stress |
| S5 | Composer | Auto-grow, keyboard, optimistic send/edit/reply, drafts, typing, emoji |
| S6 | Menus and actions | Context menus, confirm delete, copy, forward picker, dialog actions |
| S7 | Organisation | Server folders, archive, pinned per folder, unread `(N)` and taskbar 9+ |
| S8 | Search | In-chat + global, debounce, merged results, jump/highlight |
| S9 | Media | Photo download/LRU/lightbox/upload, static stickers, emoji fallback |
| S10 | Profiles/settings/login | Profile panel, settings, font scale, clear cache, logout, GUI login |
| S11 | Performance | Bounded caches, 10k/1k stress, RSS report, before/after table |
| S12 | Delivery | Remove legacy Slint and flag, final scan, `MANUAL_TESTS.md`, `FINAL_REPORT.md`, clean tree |

## Phase B — broader media

- Animated stickers, video messages and voice notes with their own caches and
  player surfaces.
- Lightbox zoom, multi-forward, mute and partial text selection graduate from
  stretch to must when phase B starts.

## Phase C — platform and accounts

- Multi-account, secret chats, calls, i18n, WASM plugins, expanded Vim mode,
  theme editor and a light theme (explicitly out of phase A).

## Beyond the horizon

- Porting `tg-ws-proxy` inside the client: a separate networking project with
  its own WebSocket/obfuscated2 tests; the bridge stays unchanged in phase A.
- Full Tantivy-style local indexing is intentionally not planned; search uses
  the bounded cache plus `messages.search`.
