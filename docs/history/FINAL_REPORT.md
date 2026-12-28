# tg-rs phase A delivery report

> **Historical scope note (2026-12-12 docs-polish-2):** this report
> describes the Phase A delivery. Every number in “Performance” below is
> a **headless mock** figure (`--mem-report` workload, no window, no
> renderer, no tdjson) — explicitly **not** GUI memory. Release-GUI
> measurements taken later (2026-12-11) are tabled after “Performance”;
> the numeric memory budget is ≤200 MB Private Working Set after-scroll
> (settled 2026-12-12; see [MEMORY.md](../MEMORY.md) §0). Ignored tests (3, td-core real-tdjson) are
> listed in [STATUS.md](../STATUS.md) appendix. Current backend truth:
> TDLib default, grammers frozen escape hatch (ADR 0010); tiny-skia
> default renderer (ADR 0011).

## Scope

Phase A replaces the Slint UI and app layer with **Iced 0.14.0** while
preserving the grammers protocol adapter, `SqliteSession`, the live update
stream and the SOCKS5→obfuscated2→tg-ws-proxy bridge. The frozen Slint tree is
kept on branch `slint-version` at tag `slint-final`.

Stage evidence and commit hashes live in [PROGRESS.md](../PROGRESS.md);
trade-offs live in [DECISIONS.md](../decisions/DECISIONS.md) and
`adr/`. Automated coverage is recorded in [FEATURES.md](../FEATURES.md);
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

Final commits `29b9587` through `55d0dfd` passed all five gates on the complete workspace:
`cargo fmt --all -- --check`, strict `cargo clippy --all-targets --all-features
-- -D warnings`, and `cargo test --all` with **130 passing tests** (10
layout-core, 72 tg-core, 22 tg-app, 12 tg-ui lib + 1 tg-ui binary, 10 hidden
layout harness, 2 Iced smoke, 1 root binary; 0 doc tests). Staged
`gitleaks protect --staged` and the full `gitleaks git .` history scan are
clean. `tg-rs --mock` stayed alive for 12 seconds without a panic.

All live/visual behavior is **Manual-pending**.

## Performance

Budgets: idle RSS ≤150 MiB, after 10k messages ≤250 MiB, warm start ≤2 s,
worst scroll frame ≤50 ms. The offline `--mem-report` workload ingests 1,000
dialogs and 10,000 messages into `tg-app::State` and times a bounded wrap
scroll simulation without opening a window or a Telegram client.

| Metric | Target | Measured (`29b9587`) |
| --- | ---: | ---: |
| Startup to fixtures | ≤2,000 ms | 4 ms |
| Idle working set | ≤150 MiB | 8.91 MiB |
| Loaded working set (10k/1k) | ≤250 MiB | 12.25 MiB |
| Scroll total, 10k rows | — | 23 ms |
| Worst 100-row batch | ≤50 ms | 0 ms |
| Retained rows / dialogs | 500 / 1,000 steady state | 10,000 / 1,000 in the stress fixture |

The stress fixture intentionally retains all 10,000 rows; the steady-state
history cap of 500 rows per chat is exercised by the app tests. These are
headless numbers: native wgpu/tiny-skia timings and the Telegram Desktop
baseline columns in `MANUAL_TESTS.md` are filled in by the owner.

### Release GUI measurements (2026-12-11, release binary, owner's machine)

Facts of record from PROGRESS / MEMORY.md §4 — metric, renderer, backend
and scenario named per row; do not compare across metrics (§0 vocabulary):

| Scenario | Renderer / backend | Working Set | Private |
| --- | --- | ---: | ---: |
| Mock idle | wgpu default (Vulkan) | 197 MB | 247 MB |
| Mock idle | wgpu DX12 | 132 MB | 177 MB |
| Mock idle | wgpu Vulkan | 181 MB | 236 MB |
| Mock idle | tiny-skia | 33 MB | 16 MB |
| Real, idle cold start (no scrolling) | wgpu default | 280 MB | 309–310 MB |
| Real, idle | wgpu DX12 | 220 MB | 235 MB |
| Real, idle | tiny-skia (now default, ADR 0011) | 110 MB | 66 MB |
| Real grammers, idle | wgpu default | 253 MB | 303 MB |

After-scroll GUI sample: **Manual-pending**. Numeric budget: **≤200 MB
Private Working Set** (settled 2026-12-12; MEMORY.md §0).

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

## Fix-pass addendum (2026-11-30)

Closed from the owner's screenshots: W1 (silent exit) and V1–V12. The Iced
shell now picks its adapter from the command line: `--mock` keeps fixtures;
every other launch loads the SQLite session, starts the SOCKS5→obfuscated2
bridge, connects grammers and shows a startup banner (version, mode, session
path, proxy address and boolean flags only — never credential values). A
missing session or credentials opens the GUI login / offline banner instead of
exiting.

`tg-app::real::RealTg` implements the full app `TgClient` contract over
`tg-core`: GUI login with grammers SRP, paged dialogs, history by `offset_id`,
nonce sends reconciled by `UpdateMessageID`, edit/delete/read/pin/archive/
typing/search/profile/logout, plus a live TL→app event bridge with UI actions
prioritised over live events. `TG_READ_ONLY=1` disables every mutating call and
was used by the agent for verification; no send/edit/delete/read/logout was
issued by the agent.

Visual fixes: now-relative fixture dates and local day labels (no
`01.01.70`); shrink-to-fit bubbles through `layout-core::bubble_width` with
right/left alignment, 2/8 px grouping, 4 px tails and 34 px group avatars;
68 px sidebar rows with 48 px avatars and one-line ellipsis; the same row for
Archived; a single 56 px header with an icon search panel; semantic runeicons
with pale strokes; 8 px themed scrollbars; an anchored, closable emoji panel;
per-chat persisted drafts; `(N)` title and a Windows taskbar overlay capped at
`9+`. (Geometry superseded 2026-12-13: 62 px rows / 46 px avatars,
bubbles 430/160, header avatar block — see FEATURES.md.)

### Read-only live verification (what was actually observed)

`TG_READ_ONLY=1 cargo run` (target on the `D:` working disk) printed:

```
tg-rs 0.1.0 | mode=real | session=<data_dir>/tg-rs/session.sqlite (found) |
proxy=127.0.0.1:1443 (proxy_url=on, bridge=on) | login=session
tg-rs: status: Connection failed: open telegram session: check authorization:
request error: read 0 bytes; retry from the header
```

The process stayed alive (no silent exit), the banner and retry banner were
visible, the local bridge bound `127.0.0.1:1081`, and debug logs confirmed
`selected MTProxy DC destination=149.154.167.41:443 dc=2`. The already-running
upstream `127.0.0.1:1443` closed the connection, so **no real dialog list could
be loaded in this environment**. No Telegram mutation was attempted. The owner
must confirm real dialogs/history in the daytime smoke (`MANUAL_TESTS.md`
items 41–57) with their working proxy. This is an environment limitation, not
a code stub; the full adapter and read-only guard are implemented and covered
by offline tests.

### Remaining limitations

- Pixel-exact bubble heights still need a native renderer pass; the cache uses
  wrapped line counts with overscan.
- Spoiler/blockquote remain plain spans; animated stickers show a placeholder;
  colour emoji rely on the Windows system font fallback.
- The taskbar overlay uses the foreground window when it belongs to this
  process; an unobtrusive fallback is the `(N) tg-rs` title.
- Visual parity and all live mutations remain Manual-pending for the owner.
- `--mem-report` still runs on synthetic fixtures; real-data RSS/startup
  numbers are Manual-pending because the upstream proxy refused the read-only
  session in this environment.
