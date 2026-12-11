# ADR 0010 — TDLib is the sole backend direction; grammers retires after live smoke

Status: accepted by the owner on 2026-12-10.

## Context

ADR 0009 migrated the protocol layer to TDLib behind the `TgClient`
seam, keeping grammers as fallback until parity. Since then `TdTg`
implements the whole `TgClient` boundary (see
[tdlib-cookbook](../tdlib-cookbook.md)), the default backend flipped to
TDLib, and the offline suite is green (304 passed, 3 ignored live
tdjson tests). Maintaining two protocol stacks doubles agent context
and test surface: grammers work means hand-carried TL plumbing
(pts/qts/seq, SRP, raw sends), while TDLib ships generated typed Rust
APIs for the official schema — the compiler is the documentation.

## Decision

- TDLib is the only backend we develop against. New features land on
  the TDLib path only.
- grammers/`tg-core` is **frozen**: no new features, only security and
  build fixes until retirement. Parts of `tg-core` still used by the
  TDLib path (proxy bridge for the SOCKS5 route, `perf`, pixel decode)
  stay maintained until the native MTProto proxy route is proven live,
  then are re-evaluated.
- Removal gate (all required): owner live smoke passes (phone → code →
  2FA, invalid-code fast fail, dialogs/folders, history, send/edit/
  delete, media, upload, reactions, logout→relogin), RSS/startup
  measured in real mode against a budget the owner sets, and one
  release with `TG_BACKEND=grammers` as escape hatch. After that,
  grammers code moves to a tag archive (precedent: `slint-final`) and
  `PORTING.md` is updated. The SQL session file on disk is never
  deleted by the agent.
- Agent-facing API discipline: typed `tdlib_rs` calls only, names
  verified against the generated types, new calls recorded in
  [tdlib-cookbook](../tdlib-cookbook.md) (see AGENTS.md).

## Consequences

- One protocol surface for agents and tests; `MockTg` remains the
  offline test double for `Worker`.
- RSS/binary grow by tdjson; the low-memory positioning is redefined
  against tdesktop-class clients, not against the mock numbers.
- TDLib owns its session/cache formats; the grammers SQLite session is
  not imported (one fresh TDLib login is expected, not a bug).
- Supply chain: `download-tdlib` fetches a pinned tdjson binary at
  build time (tdlib-rs 1.4 → tdjson 1.8.61). Version bumps are
  deliberate changes with the test suite as the gate; vendoring
  `td_api.tl` is deferred until a version bump requires it.

## Open owner decisions

- RSS budget in MB with one chat open (carried from ADR 0009).
- Native MTProto proxy vs SOCKS5 bridge as the default external route,
  after the live smoke discriminates them.

## Addendum (2026-12-11/12, docs-polish-2)

The removal gate above was fixed **numerically** in PROGRESS.md
(2026-12-11): seven PASS criteria — (1) login on all three routes,
(2) folders/order/pinned correct, (3) history both directions without
reopening, (4) send/receive + reactions + reply quotes, (5)
logout→relogin, (6) launch→dialogs ≤30 s, (7) release-GUI memory in the
canonical scenario (MEMORY.md §0/§4) at or below the budget. Criterion
(7)'s numeric value was settled 2026-12-12: Private Working Set
≤200 MB, release GUI, after-scroll (see DECISIONS.md). Retirement remains gated:
escape-hatch release first, then the removal slice, PORTING update and
archive tag. None of this has been owner-verified live yet
(Manual-pending).
