# tg-rs map of content

Open this repository as an Obsidian vault to browse the docs as a tree and a
graph. The vault config ignores `reference/`, `target/`, `.agents/` and
`bakeoff/` so the graph only shows project material.

## Start here

- [README](../README.md) — what the client is and how to run it.
- [AGENTS](../AGENTS.md) — the rulebook for agents working in this repo.
- [Architecture](ARCHITECTURE.md) — workspace, data flow, persistence, bounds.
- [Roadmap](ROADMAP.md) — phases and where the project is going.
- [Release gates](MVP.md) — v0.1/v0.2/v0.3 definitions and the gates.
- [Backlog](BACKLOG.md) — owner-ordered work queue.
- [Progress](PROGRESS.md) — the evidence ledger and live-check results.
- [Ideas](IDEAS.md) — post-MVP candidates with sources.

## Working documents

- [Features](FEATURES.md) — what works today and what was verified how.
- [Audit](AUDIT.md) — TIDY-1 findings A01–A22.
- [Cleanup report](CLEANUP_REPORT.md) — repository cleanup evidence.
- [Final report](FINAL_REPORT.md) — Phase A delivery notes.
- [Manual tests](MANUAL_TESTS.md) — archived owner-live checklist; the owner tests interactively and reports to [PROGRESS.md](PROGRESS.md).
- [Verification](verification.md) — early protocol verification.
- [Rust review](rust-review-report.md) — review of the legacy Slint tree.
- [Porting](PORTING-details.md) · [provenance](../PORTING.md) — what came from Telegram Desktop and how.

## Decisions

- [Decision ledger](decisions/DECISIONS.md) · [request classes](decisions/REQUEST_CLASSES.md) · [grammers over tdlib](decisions/0001-grammers-over-tdlib.md) · [Slint for UI](decisions/0002-slint-for-ui.md) · [security before code](decisions/0003-security-before-code.md)
- ADRs: [index](adr/README.md) · [0001 GPLv3](adr/0001-relicense-gplv3.md) · [0002 rewrite](adr/0002-ui-app-rewrite.md) · [0003 search](adr/0003-local-search.md) · [0004 Iced](adr/0004-iced-0-14.md) · [0005 subscription bridge](adr/0005-tokio-subscription-bridge.md) · [0006 layout as data](adr/0006-layout-as-data.md) · [0007 workspace](adr/0007-workspace-crates.md) · [0008 no Tantivy](adr/0008-no-tantivy-in-new-core.md) · [0009 TDLib](adr/0009-tdlib-evaluation.md) · [0010 sole backend](adr/0010-tdlib-sole-backend.md) · [0011 renderer](adr/0011-renderer-backend.md) · [0012 tray/notifications](adr/0012-notifications-tray-start-minimized.md) · [TDLib cookbook](tdlib-cookbook.md)

## Memory / storage / audit evidence

- [Memory](MEMORY.md) — canonical metric vocabulary, measurements, settled budget (≤200 MB Private after-scroll).
- [Storage](STORAGE.md) — STOR-1 analysis + implemented STOR-2 policy.
- [Status](STATUS.md) — audit-table sync, vendor patch record, ignored tests.
- [tdlib-rs review](TDLIB_RS_REVIEW.md) — vendored-crate review and A/B/C/D options (B-lite taken).

## Crate maps

- [layout-core](../crates/layout-core/AGENTS.md) · [tg-core](../crates/tg-core/AGENTS.md) · [td-core](../crates/td-core/AGENTS.md) · [tg-app](../crates/tg-app/AGENTS.md) · [tg-ui](../crates/tg-ui/AGENTS.md)
