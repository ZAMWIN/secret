# tg-rs phase A delivery report

## Scope

Phase A replaces the Slint UI and app layer with **Iced 0.14.0** while
preserving the grammers protocol adapter, `SqliteSession`, the live update
stream and the SOCKS5→obfuscated2→tg-ws-proxy bridge. The frozen Slint tree is
kept on branch `slint-version` at tag `slint-final`.

Stage evidence and commit hashes live in [PROGRESS.md](PROGRESS.md);
trade-offs live in [DECISIONS.md](docs/decisions/DECISIONS.md) and
`docs/adr/`. Automated coverage is recorded in [FEATURES.md](docs/FEATURES.md);
the owner's live verification is in [MANUAL_TESTS.md](MANUAL_TESTS.md).

## Architecture delivered

| Crate | Role |
| --- | --- |
| `crates/layout-core` | Pure wrap/bubble/date algorithms from the bake-off winner plus the hidden harness |
| `crates/tg-core` | Protocol adapter boundary (grammers/bridge/pure helpers preserved from the Slint tree) |
| `crates/tg-app` | Single-writer `Worker`, `State`, `Delta`, `UserAction`, `TgClient`, `MockTg`, persistence, layout config |
| `crates/tg-ui` | Iced shell: dark tokens, rail, sidebar deltas D1–D7, virtualised feed, composer, menus, subscription bridge |

## Verification

- `cargo fmt --all -- --check`
- `cargo clippy --all-targets --all-features -- -D warnings`
- `cargo test --all` (offline fixtures only; no network, no session, no `.env`)
- `gitleaks protect --staged` per commit and `gitleaks git .` at delivery
- Hidden layout harness: `tests/layout_core_harness.rs`

Counts and hashes are filled in by the final stage when the gates have run on
the complete tree. All live/visual behavior is **Manual-pending**.

## Performance

Budgets: idle RSS ≤150 MiB, after 10k messages ≤250 MiB, warm start ≤2 s,
worst scroll frame ≤50 ms. The offline `--mem-report` workload and its
before/after table are recorded here once S11 is complete. The owner fills the
Telegram Desktop baseline columns in `MANUAL_TESTS.md`.

## Toolchain adaptations

- Rust/Cargo 1.99.1, Python 3.14.8 and gitleaks 8.30.1 were available.
- `cmake`, `uv` and `llvm-profdata` were absent: the Qt/tdesktop baseline is
  pre-approved and skipped, research-sources is skipped, and PGO falls back to
  `-Ctarget-cpu=native`. No Qt code was compiled.

## Known limitations

- The phase A shell runs against `MockTg` fixtures: login, dialogs, history,
  sends and menus are exercised in-process. Wiring the grammers adapter to the
  new worker for a live account is intentionally left outside the automated
  night run; the owner's live smoke is the acceptance gate.
- Visual fidelity, colour glyph rendering and native wgpu/tiny-skia selection
  cannot be graded offline. They are Manual-pending in `MANUAL_TESTS.md`.
- Feed heights are estimated once from wrapped line counts and cached by
  `(message id, width, scale)`; a real renderer pass is needed for pixel-exact
  rows. Overscan is three rows.
- Spoiler and blockquote entities render as plain spans; animated stickers show
  a placeholder; colour emoji rely on the Windows system font fallback.
- Tantivy and the Slint tree are archived on `slint-version` at `slint-final`,
  not carried into the new crates. Local search is a bounded cache scan merged
  with server results.
- PGO and the interactive telemetry infographic are omitted cleanly because
  `llvm-profdata` is unavailable; `PROGRESS.md` is the primary ledger.
