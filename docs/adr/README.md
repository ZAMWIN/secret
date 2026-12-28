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
| [0012](0012-notifications-tray-start-minimized.md) | System notifications, tray, start minimized | **Accepted by owner direction 2026-12-12.** Phase 1 (start-minimized env opt-in) and phase 2 (tray + balloons, implemented 2026-12-13 under the owner's all-tracks direction) in code; owner live verification Manual-pending (T17). |

## Earlier ADRs (historical)

[0001](0001-relicense-gplv3.md) GPLv3 ·
[0004](0004-iced-0-14.md) Iced 0.14 ·
[0005](0005-tokio-subscription-bridge.md) tokio subscription bridge ·
[0006](0006-layout-as-data.md) layout as data ·
[0007](0007-workspace-crates.md) workspace crates ·
[0008](0008-no-tantivy-in-new-core.md) no Tantivy in new core.

Archived migration decisions: [0002](../history/adr/0002-ui-app-rewrite.md)
Slint rewrite (see 0004 and 0007) · [0003](../history/adr/0003-local-search.md)
Tantivy during migration (see 0008).
