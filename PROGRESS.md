# Progress

- 2026-11-28 01:41 +04:00 — Baseline `1e25c93`: clean tree; Rust/Cargo 1.99.1, Slint 1.19.1. Format, strict Clippy, 134 tests (125 unit/headless + 8 auth + 1 smoke), and staged gitleaks passed. No `crates/` workspace members. Cargo was offline; the existing bridge test used local loopback with a fake endpoint.
- 2026-11-28 01:46 +04:00 — S0 license `1484c74`: GPLv3, notice and port inventory; raised declared MSRV. MSRV-aware Clippy required an equivalent fixed-size hex-pair iteration. All gates passed; 134 tests.
- 2026-11-28 01:48 +04:00 — S0 complete `ced832a`: audited feature matrix, roadmap and design decisions; switched bridge verification to in-process duplex streams. All gates passed; 134 tests.
- 2026-11-28 02:00 +04:00 — S1 core `c7276a9`: `MockTg` exercises UI-action priority, non-blocking sends, failed/retry transitions, nonce-only acknowledgement and history snapshots. `RealTg` implements raw-nonce sends and a grammers stream adapter. Eight core tests passed; the simultaneous UI worktree had 135 default / 143 all-feature tests. Desktop wiring and full runtime parity remain pending.
- 2026-11-28 02:02 +04:00 — S2 `5965143`: theme-tinted SVG rail, loading and empty states, and local `HH:MM` separate from dialog preview dates. Gates passed: 135 default / 143 all-feature tests; visual smoke Manual-pending.
- 2026-11-28 02:05 +04:00 — S3 `95a90d2`: measured width and wrapping, sender grouping, unread boundary, anchored history prepend and jump to latest. Gates passed: 136 default / 144 all-feature tests; live history smoke Manual-pending.
