# Project archive

[Project page](../../README.md) · [Current documentation](../INDEX.md) · [Verification journal](../PROGRESS.md)

These snapshots preserve the context of earlier builds. Dates, measurements,
instructions and references in the text reflect the project at that time.

## Decisions and research

| Topic | Earlier records | Current reference |
| --- | --- | --- |
| Initial setup | [Security setup](decisions/0003-security-before-code.md) | [Contributor rules](../../AGENTS.md) |
| Protocol | [Choosing grammers](decisions/0001-grammers-over-tdlib.md) · [Desktop and grammers notes (RU)](tdesktop-notes.md) | [TDLib direction](../adr/0010-tdlib-sole-backend.md) |
| Interface | [Choosing Slint](decisions/0002-slint-for-ui.md) · [Slint migration](adr/0002-ui-app-rewrite.md) | [Iced](../adr/0004-iced-0-14.md) |
| Search | [Tantivy during migration](adr/0003-local-search.md) | [Cache and server search](../adr/0008-no-tantivy-in-new-core.md) |
| Upstream comparison | [TDLib and Desktop architecture](ARCHITECTURE_REFERENCE.md) | [Client architecture](../ARCHITECTURE.md) · [Feature comparison](../FEATURE_PARITY.md) |
| TDLib | [Original vendor review](TDLIB_RS_REVIEW.md) | [Pinned version and patches](../TDLIB_RS_VENDOR.md) |
| Storage | [Initial cache investigation](STOR-1.md) | [Cache policy](../STORAGE.md) |

## Reports and checklists

| Period or topic | Records |
| --- | --- |
| Early client | [Protocol checks](verification.md) · [Slint review](rust-review-report.md) |
| Phase A | [Delivery report](FINAL_REPORT.md) · [Fix pass](FIX_PASS_3.md) · [Repository cleanup](CLEANUP_REPORT.md) |
| December 2026 | [Overnight plan](OVERNIGHT_PLAN.md) · [December 11 changes](RECENT_CHANGES-2026-12-11.md) · [December 11 checks and measurements](STATUS-2026-12-11.md) · [December 13 handoff](HANDOFF.md) |
| Owner checks | [Retired checklist](MANUAL_TESTS.md) · [Retirement decision](MANUAL_TESTS-retirement.md) |
