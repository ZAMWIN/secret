# Audit resolutions and ignored tests

The table tracks [audit findings](AUDIT.md) A01–A22. The [December 11 report](history/STATUS-2026-12-11.md)
preserves the build-specific checks and measurements. See the [journal](PROGRESS.md)
for subsequent test runs and owner reports.

## 1. Audit findings (docs/AUDIT.md A01–A22)

| ID | Status | Evidence |
| --- | --- | --- |
| A01 | Closed | `6b0c74d`; `reads.rs` lower/equal/coalesce tests. |
| A02 | Closed in code, live receipts <!-- Manual-pending --> | `2777beb`; `ChatRead` only after confirmation, one retry, badge restored (`worker.rs` read outcomes). |
| A03 | Closed | `0b5f736`; captured-chat edit validation in `worker.rs`. |
| A04 | Closed | `persist.rs` versioned files, struct defaults, legacy-shape and `.invalid` tests (extended 2026-12-11 for new settings fields). |
| A05 | Closed | `1a7f676`; query + selection epochs, stale-drop tests in `state.rs`, shell debounce test. |
| A06 | Closed | Owner re-audit (`AUDIT.md` resolutions); chat-qualified intents in `action.rs`/`worker.rs`. |
| A07 | Closed in code, live 406 delivery | <!-- Manual-pending --> `0b5f736`, `6fe1fe9`; typed suppression both adapters, worker tests with injected 406s. |
| A08 | Closed in code | `f351df3` supersedes the "partial" line in AUDIT.md resolutions: `sanitize_error_text` (`tg-core/src/tg/errors.rs`) wired into every user-facing worker error. Internal tracing of raw errors unchanged. |
| A09 | Closed | `startup.rs` banner host:port/invalid only, redaction tests. |
| A10 | Closed in code (2026-12-12) | All reviewed `%error`/`?target`/`{error:#}` sinks in tg-app/tg-ui/td-core now log by error class only (`error_class`) or not at all; persist load failures log no error payload (paths stay out); numeric chat/message ids kept. User-facing text was already sanitized (A08). Residual: server/RPC error *text* can still reach toasts via `report_error` after sanitization — by design (it is the user-facing path), live payloads <!-- Manual-pending -->. |
| A11 | Open, unverified | `proxy_bridge/obfuscated.rs` fixed-length `expect` calls not re-read this pass. Frozen grammers path (ADR 0010); parts TDLib still uses stay maintained. |
| A12 | Closed | `5ba1462`; AUDIT.md unsafe inventory still shows two taskbar rows without comments — stale inventory, pre-fix snapshot. Tray slice (2026-12-13) added a fourth unsafe site `crates/tg-ui/src/tray.rs` following the same rule (every block `// SAFETY:`-commented; icon/window/thread lifetimes documented there, live behavior is outstanding. <!-- Manual-pending --> |
| A13 | Verified, no change (2026-12-12) | Re-read: `auth_session.rs` state Mutex is held across sign-in RPCs (188/203/230) — intentional, transitions are strictly sequential and readers contend only briefly; cache publication/file locks are scoped (per-file locks, `spawn_blocking` publication). Frozen crate (ADR 0010): shrinking scopes deferred to grammers retirement, not worth the risk now. |
| A14 | Verified, no change (2026-12-12) | Re-read `mock.rs`: the std Mutex guard is never held across an await (upload/send gates are cloned out of the lock scope, then awaited); cache publication stays in `spawn_blocking`. |
| A15 | Closed in code (2026-12-12) | Shutdown semantics exercised: new worker test drops the run loop mid-gated-send; outcome sends are `let _ =` into Worker-owned receivers and the delta channel closes cleanly (no panic/hang). Reconnect still reuses the same Worker (existing behavior). |
| A16 | Verified with rationale (2026-12-12) | Live paths are bounded broadcast (td-core `UPDATE_BUFFER` 256, bridges 256, mock 512) with lag recovery by refetch; action channel is UI-paced (human rate) and delta channel is worker-paced — bounding either risks dropping must-reach actions/deltas, so unbounded is accepted here with the producers' rates as the bound. Revisit if a non-UI producer appears. |
| A17 | Closed in code (2026-12-12) | Resident histories bounded by `MAX_HISTORY_CHATS` (32) with LRU eviction in `State::touch_history` (selected chat and chats with unsent rows are never evicted; soft bound if all are protected). Test covers the bound + unsent pinning. |
| A18 | Open (grammers session, Unix only) | Session file mode tightening not re-checked; becomes obsolete only when grammers retires (ADR 0010 gate), not before. |
| A19 | Closed (2026-12-12) | `imp` modules in `links.rs` now carry doc comments (policy lives in the allowlists; native dispatch is live-manual only by design). |
| A20 | Closed (2026-12-12) | The constant-only reconnect test pinned a dead const: `RECONNECT_DELAY` had no production caller (stream doc: caller owns reconnect/backoff), so const + test were removed. Mock fixture `allow` left as-is (fixture ergonomics, compiles warning-free under clippy -D warnings). |
| A21 | Closed (2026-12-12) | Re-validated by grep + build: `thiserror`/`layout-core` removed from tg-app (zero uses); tg-core's `thiserror` is used (`downloader.rs` derives) and stays — the original finding was half wrong. |
| A22 | Closed (2026-12-12) | `mem.rs` rustdoc fixed: no longer claims to hold the only unsafe; points at the `links.rs`/`taskbar.rs` inventory. |

Nothing is fully "obsolete because of TDLib" yet: grammers remains the
frozen escape hatch until the ADR 0010 live-smoke + RSS gate passes,
so tg-core findings stay live until that retirement.

## Appendix: ignored tests (`cargo test --all -- --ignored --list`, FIX-C)

3 ignored tests, all in `td-core`; every other test binary listed 0.

| Test | Reason (`#[ignore]` in source) |
| --- | --- |
| `session::tests::a_session_moves_from_parameters_to_the_phone_step` | starts a real TDLib instance; run with `--ignored --test-threads=1` |
| `tests::a_fresh_client_reports_the_parameters_state` | starts a real TDLib instance; run with `--ignored` |
| `tests::a_proxy_is_added_after_the_parameters` | starts a real TDLib instance; run with `--ignored --test-threads=1` |
