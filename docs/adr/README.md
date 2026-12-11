# Architecture Decision Records — index

Accepted ADRs are immutable history; a reversal gets a new ADR that
supersedes the old one. Decision summaries also live in the registry at
[DECISIONS.md](../decisions/DECISIONS.md). Open questions are **OWNER
DECISION** items there, not ADRs, until the owner decides.

## Current direction

| ADR | Title | Status |
| --- | --- | --- |
| [0009](0009-tdlib-evaluation.md) | Evaluate TDLib for the full-feature goal | Accepted 2026-12-08 (with the 2026-12-10 placement deviation noted inside) |
| [0010](0010-tdlib-sole-backend.md) | TDLib is the sole backend direction; grammers retires after live smoke | **Accepted by the owner 2026-12-10.** TDLib is the default; grammers frozen as escape hatch. Removal gate is numeric (7 criteria in [PROGRESS.md](../PROGRESS.md)); retirement stays gated on it. |
| [0011](0011-renderer-backend.md) | Renderer backend default (tiny-skia) | **Accepted by owner direction 2026-12-11.** tiny-skia default; wgpu opt-in. (Its ≤150 MB rule decided the renderer, not the product memory budget — settled 2026-12-12 as ≤200 MB Private after-scroll; see DECISIONS.md.) |

## Earlier ADRs (historical)

[0001](0001-relicense-gplv3.md) GPLv3 ·
[0002](0002-ui-app-rewrite.md) UI/app rewrite ·
[0003](0003-local-search.md) local search ·
[0004](0004-iced-0-14.md) Iced 0.14 ·
[0005](0005-tokio-subscription-bridge.md) tokio subscription bridge ·
[0006](0006-layout-as-data.md) layout as data ·
[0007](0007-workspace-crates.md) workspace crates ·
[0008](0008-no-tantivy-in-new-core.md) no Tantivy in new core.

## Proposed (skeletons only — no decisions taken)

- **Notifications / tray / start-minimized** — owner-approved FINISH-1
  item 8 requires an ADR *before* implementation if new dependencies or
  unsafe Win32 surface are needed. No ADR file is created until that
  slice starts; the open question is registered in
  [DECISIONS.md](../decisions/DECISIONS.md) §Open OWNER DECISIONs.
