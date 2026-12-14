# STATUS-1 — audit status, vendored patch, safety checks (2026-12-11)

> Owner decision (2026-12-14 +04:00): former gate markers are kept in HTML comments only; public development proceeds. Live checks are not claimed as passed - PASS entries stay in the evidence journal.


Evidence-only pass. No code was changed for this document. Claims are
marked **Unverified** where this pass did not re-check them. Paths and
commits are as of `f54afe4` plus the uncommitted working-tree fixes
listed in section 4.

> **Sync note (2026-12-12 docs-polish-2):** sections below are the
> 2026-12-11 snapshot. Superseded in place where marked: §2 vendor gaps
> (NOTICE/PORTING entries and tdlib-rs hardening have since landed —
> see [vendor/README.md](../vendor/README.md) and
> [TDLIB_RS_REVIEW.md](TDLIB_RS_REVIEW.md) option B-lite), §4 working-tree
> items (tombstones, early-ack buffer, `Chat.has_photo` are committed —
> FIX-A/FIX-B), §6 gate counts (dated evidence of that pass; current
> counts live only in PROGRESS/run-logs and are not restated here), §7
> backup (a verified local bundle now exists; pushing remains an owner
> decision). Audit truth today: A01–A09/A12 **closed in code** (A02/A07
> live receipts; <!-- Manual-pending --> A08's “partial” line in AUDIT.md is
> superseded by `f351df3`); A10, A13–A17, A19–A22 were addressed by the
> 2026-12-12 hygiene pass (FINISH-1 item 10) — see the per-row notes:
> A10/A17/A19/A20/A21/A22 fixed in code, A13/A14 verified by re-reading
> (no change warranted), A15 exercised by a shutdown test, A16 verified
> with bounded live paths documented. Ignored tests: see the appendix.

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

## 2. Vendored tdlib-rs patch

- Location: `vendor/tdlib-rs/`, loaded via `[patch.crates-io]` in the
  workspace `Cargo.toml`. It is a modified copy of the crates.io
  package, not a `.patch` file.
- Upstream: `tdlib-rs 1.4.0`, registry checksum
  `22b81aaf77a285bb07e6e5f53d5309964af5a79d2e70fc3d03300a6ae1db4da7`
  (recorded in `vendor/README.md`).
- Exact local changes (2):
  1. `tl/api.tl`: `gift.background` field removed from the `Gift`
     constructor. tdjson 1.8.61 omits it; the generated struct required
     it and panicked in `get_chat` (owner live log 2026-12-10). The
     generator emits struct-typed `?` suffixes verbatim, so removal is
     the minimal patch; serde ignores the unknown key if a newer tdjson
     sends it.
  2. `build.rs`: `cargo:rerun-if-changed=tl/api.tl` so schema edits
     regenerate types.
- Regression evidence:
  `td_core::tests::a_gift_without_background_deserializes` parses the
  verbatim owner-log gift JSON.
- Rebase procedure is documented in `vendor/README.md`.
- Gaps found this pass: there is no `NOTICE.md`, and `PORTING.md` has
  no vendor/tdlib-rs mention (grep, 2026-12-11). **Superseded
  2026-12-12:** NOTICE/PORTING vendor entries have since landed, and the
  vendored copy was hardened (decode-error post-processing, SHA-256-pinned
  tdjson archive in a per-user cache, runtime version gate in td-core,
  observer hardening) — see [vendor/README.md](../vendor/README.md) items
  3–7 and [TDLIB_RS_REVIEW.md](TDLIB_RS_REVIEW.md). Still open as
  **<!-- OWNER DECISION --> decision:** offering the schema fix upstream; a version bump
  still relies on the manual rebase procedure above.

## 3. Open-in-system-player safety

Evidence from code, not just the allowlist:

- What reaches the opener: feed tiles render the button only when
  `crate::links::is_openable_media_path(path)` passes
  (`crates/tg-ui/src/feed.rs`, media tile branch); the shell spawns
  `links::open_path` on a blocking task and reports failures as a
  notice (`shell.rs` `open_media_path`).
- Whose path it is (verified in tg-app code): `map_message`
  (`td_real.rs`) sets `Message.media_path` to
  `PathBuf::from(&preview_file(&content).local.path)` only when
  `local.is_downloading_completed` and the path is non-empty;
  `preview_file` selects the file object by content variant (photo,
  sticker, animation, video, document, voice note, video note,
  audio). Downloads are requested by numeric file id
  (`download_file` in `start_download`), and completion (`td_live.rs`
  `expect`/`file`/`finish`) is again delivered as
  `PathBuf::from(&file.local.path)`. Our code takes TDLib's reported
  `local.path` verbatim and does not construct it from any
  sender-supplied name. **Unverified:** how TDLib itself derives
  that on-disk path (including its extension) from server metadata
  was not audited here — "TDLib-managed" is proven only up to the
  `local.path` boundary our code consumes.
- Sender-controlled names (verified in `td_real.rs`): the document
  `file_name` is used as the caption/text fallback
  (`document_caption`, also at the `MessageDocument` caption site)
  and the audio `file_name` as the track-label fallback when title
  and performer are both empty (`track_label`). A grep of `tg-app`
  found no use of those sender `file_name` fields in forming
  `media_path`; the only other `file_name()` uses are on local
  outbound attachment paths (`worker.rs`, `mock.rs`).
  **Unverified:** that no other content variant or adapter path
  uses a sender name for a filesystem purpose outside the files
  searched in this pass.
- The grammers downloader builds cache paths from the numeric file
  id plus a kind-fixed extension (`cache_path`:
  `{file_id}.{jpg|webp}` in `tg-core/src/tg/downloader.rs`), not
  from a sender name.
- The check itself (`links.rs`): the final `Path::extension` must be in
  {mp3, wav, ogg, opus, m4a, flac, mp4, mov, webm, gif, pdf, txt, md,
  jpg, jpeg, png, webp}. By construction that already denies:
  double extensions (`a.mp3.exe` → `exe`), trailing dot/space
  (`a.mp3.` → no usable extension), NTFS ADS (`a.mp3:stream` →
  extension `mp3:stream`), and executable/script types
  (.lnk/.scr/.js/.hta/.bat/.cmd/.ps1/.msi/.jar are not listed).
  Dedicated tests for the double-extension, trailing-dot/space,
  ADS, executable/script, and path-separator cases were added in
  FIX-C (`links.rs` tests); see the tg-ui test run for results.
- No confirmation prompt exists. The allowlist excludes executables
  outright instead of asking (Telegram Desktop asks). PDFs are allowed
  intentionally (documents).
- Residual risk: a file whose final extension is allowlisted but whose
  content is not media opens in the registered handler and simply
  fails to play; `ShellExecuteW("open")` does not execute it as a
  program. **<!-- OWNER DECISION --> decision:** keep allowlist-only, or add a
  confirmation for documents (pdf/txt) as well as media.

## 4. Send path ids and avatar removal

Send mapping (TDLib path):

- Optimistic row: negative id, `random_id` set (`worker.rs`
  `send_to`/`send_sticker_to`).
- `TdTg::send`/`send_sticker` await `sendMessage`, register
  `response.id -> random_id` in the bridge ack registry
  (`td_real.rs`), and return `Acknowledgement { id: response.id }`.
  Per the transport slice, that response id is the local id that
  `updateMessageSendSucceeded.old_message_id` later references.
- `updateMessageSendSucceeded` → `LiveEvent::Acknowledged`
  (server id) → worker rewrites the optimistic row.
- **Working tree (uncommitted at time of writing):** `State` merges
  upserts by `random_id` and `finish_send` keeps an already-acked
  server row instead of inserting the direct-response (local-id) copy.
  Regression tests cover: optimistic → server NewMessage → ack →
  direct response (state test), and direct-after-ack (worker test).
  **Not covered:** succeeded-event arriving *before* the `sendMessage`
  response registers the ack mapping. In that order the bridge drops
  the ack (`take_ack` miss, debug log) and relies on the direct
  response + NewMessage copies. This is believed near-impossible
  (the response is produced locally, confirmation needs a server round
  trip) but is **unverified live**.
- `updateMessageSendFailed` maps through the same registry; with no
  registered row it refetches and emits `Edited` (`td_live.rs`).

Avatar removal:

- `map_chat` always sets `avatar: None` (`td_real.rs`); decoded images
  arrive separately as `AvatarReady`. The working-tree preservation
  rule in `place_chat` therefore cannot distinguish "not decoded yet"
  from "photo removed": after a real removal the stale avatar stays
  until restart or a new `AvatarReady`. The inverse case has no test.
  **<!-- OWNER DECISION --> decision:** accept stale-until-restart, or add an explicit
  has-photo signal to the `Chat` model and clear on its absence.

## 5. Spawn inventory (tokio::spawn / spawn_blocking)

Detached = JoinHandle dropped; errors go to the outcome channel, a
log, or nowhere, as noted.

| Site | Handle | Errors go to |
| --- | --- | --- |
| `td_live.rs` bridge loop (`spawn` fn) | Dropped | Loop ends on closed stream; per-update errors logged inside handlers. |
| `td_live.rs` typing fetch (cache miss) | Detached | Fallback `"Peer"`; result cached. |
| `td_live.rs` folders republish | Detached | `fetch_one_folder` warns per failed folder. |
| `td_live.rs` `spawn_chat_upsert` | Detached | **Swallowed silently** (`if let Ok` in `emit_chat_upsert`). |
| `td_live.rs` `spawn_edited` | Detached | **Swallowed silently**; see hazard below. |
| `td_real.rs` dialog/folder fetch | Kept (`Vec<JoinHandle>`, awaited in order) | Warn-logged per item. |
| `worker.rs` send/sticker/upload/read spawns | Detached, completion via outcome channels owned by `Worker` | `finish_send`/`finish_upload`/`finish_read` handle; must-reach semantics preserved. |
| `worker.rs` edit/delete/send-text | Not spawned — awaited inline in `handle` | Toast/status via `report_error`; edit→delete ordering preserved **in the worker**. |
| `tg-ui shell.rs` spawn_blocking (drafts, preferences, links, file pick) | Awaited via `Task::perform` | Notice/draft-save state; prefs/draft failures keep dirty flags. |
| `tg-core cache.rs` cleanup `spawn_blocking` | Detached (intentional) | Ignored (temp cleanup). |
| `tg-core` pixels/downloader encode | Awaited | Propagated as errors. |
| `tg-core proxy_bridge` accept loop | Detached | Loop logs/ends on error (test-covered paths). |

Flagged hazard from `6bd2a50`: **edit/delete ordering vs the bridge.**
Worker-side Edit/Delete are serial, but the bridge refetch for an edit
now runs in a detached task; if the user deletes the message before
that refetch returns, the late `Edited` upsert resurrects the row.
No tombstone exists in `State`. **<!-- OWNER DECISION --> decision:** fix priority and
shape (deleted-id tombstones vs sequencing refetches per message).

## 6. Gates run in this pass (working tree incl. uncommitted send/avatar fixes)

- `cargo fmt --all -- --check` — exit 0.
- `cargo clippy --all-targets --all-features -- -D warnings` — exit 0.
- `cargo test --all` — 370 passed, 0 failed, 3 ignored.
- `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps` — exit 0.
- `gitleaks git .` — 273 commits scanned, no leaks.
- Mock smoke: `cargo run -- --mock` never exits by design (it is the
  GUI), so the built binary was started and killed after 8 s:
  process alive, stderr empty. The literal `cargo run -- --mock`
  command was **not** run to completion.

Release `--mem-report` (headless workload, no renderer): startup to
dialogs 3 ms, loaded working set 14.53 MiB, worst 100-row batch 0 ms
— vs debug 13.76 MiB / 4 ms. Release GUI measurement (2026-12-11,
session auto-load, samples at 20/45/75 s, no scrolling interaction):
Private Working Set 309–310 MB, Working Set 280 MB, single process.
That exceeds the owner's debug Task Manager figure (~201 MB working
set) and the "measured × 1.1" budget idea is rejected at this number.
Proposed budget ≤200 MB Private after scrolling — currently FAILING;
a memory slice (decoded-image/GPU texture retention, TDLib caches)
is needed before the ADR 0010 gate can pass. The budget itself
remains a decision in <!-- OWNER DECISION --> `docs/MVP.md`.

## 7. Notes on the "not done" items

- Partial text selection: `iced_widget 0.14.2` does ship
  `src/text_editor.rs` (verified in the registry copy), so a
  read-only `TextEditor` overlay for copy-selection is feasible
  without a custom widget — ignoring its edit actions makes it
  display-only. Not implemented; scope decision is the owner's.
- RX-4: `getMessageAvailableReactions` exists in the vendored schema
  (`tl/api.tl`, `getMessageAvailableReactions chat_id message_id
  row_size`). But there is no reaction picker yet (chips toggle
  existing reactions; the menu offers 👍), so a precheck has nothing
  to constrain until a picker is built. Live error codes are still
  unknown; rollback (RX-3) covers rejections meanwhile.
- Backup: all commits are local. `gitleaks git .` is clean (above).
  **<!-- OWNER DECISION --> decision:** push to a private remote or at least
  `git bundle create` off-disk; not done in this pass (no remote
  changes per repo rules).

## Unverified claims

- Succeeded-before-response ack order (section 4) — reasoned, not observed.
- Double-extension / ADS / trailing-dot denials (section 3) — by
  `Path::extension` construction, no dedicated tests.
- A10, A11, A13, A14, A20, A21, A22 statuses — not re-read this pass.
- Release GUI memory after scrolling/interaction — measured only at
  idle cold start (310 MB Private, section 6); after-scroll sample
  outstanding.
- Grammers ~150 MB comparison figure — owner's recollection, not measured here.

## Appendix: ignored tests (`cargo test --all -- --ignored --list`, FIX-C)

3 ignored tests, all in `td-core`; every other test binary listed 0.

| Test | Reason (`#[ignore]` in source) |
| --- | --- |
| `session::tests::a_session_moves_from_parameters_to_the_phone_step` | starts a real TDLib instance; run with `--ignored --test-threads=1` |
| `tests::a_fresh_client_reports_the_parameters_state` | starts a real TDLib instance; run with `--ignored` |
| `tests::a_proxy_is_added_after_the_parameters` | starts a real TDLib instance; run with `--ignored --test-threads=1` |
