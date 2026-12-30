# Decisions

| Stage | Context | Alternatives | Decision and trade-off |
| --- | --- | --- | --- |
| S0 | Slint 1.19.1 sets the build floor | Retain the inaccurate declaration; downgrade Slint | Declare Rust 1.95 and keep Slint. Rust 1.99.1 is the verified toolchain; no build was run on exactly 1.95. |
| S0 | GPL-derived ports | Replace the ports; adopt GPL | Adopt GPLv3 or later; see [ADR 0001](../adr/0001-relicense-gplv3.md). |
| S0 | Preserve working sign-in during the rewrite | Big-bang replacement; incremental migration | Migrate through a feature-gated path; see [ADR 0002](../history/adr/0002-ui-app-rewrite.md). |
| S0 | Local search backend | Replace with a cache scan; retain; expand | Retain Tantivy's existing scope; see [ADR 0003](../history/adr/0003-local-search.md). |
| S0 | Feature and roadmap documents already exist under `docs/` | Move them to root; duplicate them; update in place | Update in place to preserve inbound links from research and verification notes. |
| S0 | Automated tests must not contact Telegram | Read application data; run local fixtures | Run with Cargo offline. Baseline includes an existing loopback test with a fake MTProto endpoint; the proxy contract should also be testable with in-process byte streams. |
| S0 | Existing bridge integration opened loopback sockets | Keep socket-level test; exercise shared relay with `tokio::io::duplex` | Exercise the same SOCKS5 exchange, DC mapping, upstream handshake and encrypted relay with in-process streams. TCP listener setup is no longer exercised by this test. |
| S1 | Nonce ownership | Match text/time; rely on grammers' generated nonce; supply a nonce in TL | Use `messages.sendMessage` and reconcile on `UpdateMessageID`; retry the same nonce. The prototype holds pending sends in memory only. |
| S1 | Scope of the parallel app core | Change the default executable first; introduce a library boundary | Compile `v2` separately and test it against a channel-based fixture. It starts with text sends and live message acknowledgements; legacy remains the default entry point. |
| S2 | Dialog navigation and timestamp presentation | Emoji icons and shared relative timestamp; monochrome icons and local clocks | Use original theme-tinted SVGs in a separate rail, move Archive into the rail, and format bubble clocks independently of dialog previews. |
| S3 | History layout and grouping | Count rows or estimate height; use measured row positions | Keep the existing pixel anchor for prepends. Group known consecutive senders within five minutes and break groups at day and unread boundaries. Let the reader jump to the latest message without a history refetch. |
| S4 | Text sends and drafts | Let grammers choose a new nonce; share an explicit MTProto send with the desktop and v2 core | Reconcile by Telegram `random_id`, keep failed sends in memory, and run send jobs off the worker. Local drafts are keyed by chat and saved separately from the session. Reply jumps currently target loaded rows; quick emoji append to the draft. |
| S5 | Menu targets | Use the selected row; capture stable peer and message IDs | A menu can outlive a sidebar reorder. Destructive confirmation carries the original target and the worker verifies outgoing ownership. The forwarding picker lists conversations already loaded by the client. |
| S6 | Folder order and unread | Evaluate server filter rules on cached dialogs; use Windows taskbar overlay for the inbox | Explicit pins precede category matches in server order, and `inputPeerSelf` only matches Saved Messages. Each rail badge counts loaded chats with unread messages or a manual unread mark once. The count can be partial during paging or at the dialog cap. Title and overlay retain the non-archived message total of the loaded pages. |
| S7 | Search paging and navigation | Keep Tantivy; combine its cached matches with a cancellable Telegram cursor | The server snapshot wins on duplicate message IDs. Navigation to a result loads the history ending at that message without marking the inbox read; Jump to latest resumes the live feed. |
| S8 | Attachment transfer and cache | Fetch full photos on opening the lightbox; publish completed files by recency | Previews render before the full download. Completed entries are bounded at publication; in-flight temporary files are separate. Upload cancellation applies while reading and transferring bytes, before Telegram receives the final send request. A caption does not modify the chat draft. |
| S9 | Sticker and emoji rendering | Decode still WebP and prefer the existing FemtoVG renderer on Windows | The system supplies emoji fallback fonts. The explicit `SLINT_BACKEND` override remains available; the default backend is used if renderer selection fails. The offline fixture does not validate color glyphs on the physical display. |
| S10 | Account state and preferences | Use the draft file's atomic JSON writer for preferences; read legacy settings until the first save | The profile only shows presence reported by Telegram. Logout invalidates authorization with a bounded wait and closes the sender pool before removing the local session. Appearance settings remain after logout. |
| S11 | Resource limits | Keep one 500-row feed, 1,000 loaded dialogs and fixed decoded image size classes | Older paging stops at the feed ceiling; server search can open an older window. Search can open an uncached dialog by displacing the last cached row. Thumbnails and avatars trade resolution for smaller steady-state allocations; the lightbox uses a separate larger image. |
| S12 | Desktop consolidation | Keep one worker and the S2–S11 Slint entry point; retire the parallel `v2` core | Integrate the mockable send boundary and the full grammers update stream. Only the worker installs a reconnected session, and history results resolve the sidebar row by peer at completion. Shorter command paths still await the existing protocol functions. |
| S12 | Media budget headroom | Share decoded pixels with Slint and account for incomplete downloads | Queued media holds a slot until Slint consumes it. Use 152 MiB for completed files in the managed cache and reserve 48 MiB for three active downloads. New avatar files share the same cache and cleanup; the old avatar directory is left intact. |
| A/Iced S0 | Iced version and runtime | Older Iced 0.13 with the `Application` trait; latest stable 0.14 with the functional API | Pin 0.14.0 (Rust 1.88), wgpu primary + tiny-skia fallback, tokio executor inside `#[tokio::main]`. MSRV becomes 1.88 and the old `Application` trait code is not used. |
| A/Iced S0 | Worker bridge | `Arc<Mutex<Store>>` in Iced state; poll from a timer | A Tokio worker owns state and is bridged by `Subscription::run` + `stream::channel`; biased `select!` gives UI actions priority and no lock crosses an await. |
| A/Iced S0 | Panel customisation | Hard-coded layout or a visual editor in phase A | `LayoutConfig` in TOML with panel order, rail side and widths; tdesktop default. Manual file editing only in phase A, dark theme only. |
| A/Iced S1 | Layout seed | Use `iceman.rs` (82/100) as the seed | Use the `hy4flash.rs` winner (88/100) and merge only iceman's long-word flow; keep saturating arithmetic and add a shared hidden harness with a measurement counter. |
| A/Iced S1 | Workspace and search | Single crate with a feature flag; carry Tantivy forward | Four new workspace crates with the Slint root as a strangler until S12. New-code search scans the bounded cache and merges with `messages.search`; Tantivy stays legacy-only. |
| A/Iced S0 | Optional toolchain evidence | Skip vendoring and clones | uv/cmake/llvm-profdata are absent, so research-sources, native PGO build and Qt baselines are skipped with a record; Python 3.14 keeps telemetry optional; `../PROGRESS.md` is the primary ledger. |
| A/Iced S11 | Working-set measurement | Pure-RSS estimate from the allocator; Win32 API | Use `K32GetProcessMemoryInfo` behind `cfg(windows)`. This single documented `unsafe` Win32 call is the only exception to the no-unsafe target; all other new code is safe Rust. |
| A/Iced S4 | Feed virtualisation | Full 10k-row build; exact measured heights | Height cache keyed by `(id,width,scale)` plus an index window with three-row overscan. Heights are estimated once from wrapped line counts. A real renderer pass is required for pixel-exact row heights (Manual-pending). |
| A/Iced S0 | Real-account wiring in phase A | Wire grammers directly into the new worker during the night run | Keep the proven adapter behaviour in the frozen Slint tree and run the Iced shell against `MockTg` for the whole automated acceptance. The owner verifies visuals in the morning; live-account wiring is an explicit phase A limitation recorded in `../FINAL_REPORT.md`, never a silent stub. |
| Scroll fix | Keep a stable scroll extent for dialogs and variable-height bubbles | Estimated bubble heights with spacer rows; measured layout | Virtualize fixed-height dialogs with spacers that account for every row. Use a [measured feed window](#measured-feed-window-2026-12-31) with a bottom anchor for history. |
| FP3-4 | Prevent real-world Unicode dialog labels from wrapping | Character-count truncation; renderer-specific font measurement | Keep rows at the shared layout-core height (68 px then; 62 px since the 2026-12-13 design port), disable wrapping and truncate to a width budget. Iced view construction has no active renderer measurement, so widths use a Unicode-aware estimate and require visual confirmation (Manual-pending). |
| FP3-2/3 | Connect live media and profile photos to Iced without leaking protocol types or stalling startup | Pass Grammers messages through app models; decode in the UI; eagerly fetch every dialog avatar | Keep opaque download handles in the `tg-core` boundary, cap raw handles at 1,000 FIFO entries, normalize previews off-thread, and request a bounded overscan window from feed scrolling. Reuse the shared on-disk LRU and preserve media aspect ratio. Request chat and group-sender avatars only for visible rows/messages, cache sender references in a bounded FIFO, and cap concurrent avatar downloads at three. Cool down failed preview retries for 30 seconds; retain initials as fallback. Full-size lightbox promotion remains separate work. |
| Photo viewer | Let people inspect received photos without allocating unbounded decoded images or blocking the UI | Render the raw full-size file directly; download only the feed thumbnail | Open a layered dark viewer immediately with the feed preview, download the highest Telegram photo size in the background, and decode off-thread to the existing 1,440 px Lightbox class with bounded input/allocation and queue slots. Escape, close control, and backdrop dismiss it. |
| Stabilization | Recover from login and transport errors and finish queued draft writes | Fall back to fixture data; let every edit write independently | Keep the current credential screen after a rejected submission and start a fresh real worker on reconnect. Write one draft snapshot at a time, atomically replace the file, and drain the newest queued snapshot before closing the window. |
| Audit fix | Clear unread locally | Wait for a dialog refresh; reuse `ChatUpsert` | Add `Delta::ChatRead` so the worker and the UI clear the badge and folder counters together, including messages read while the chat is open. |
| Audit fix | Read history up to a message id | Keep `Client::mark_as_read` (whole dialog) | Invoke `messages.ReadHistory`/`channels.ReadHistory` with the newest loaded id, so a message that arrives mid-open is not silently marked read. |
| Audit fix | Forward mode | A separate picker overlay; a chat-list dropdown | `Forward` puts the app in a mode where the next chat click sends the message, with a cancel banner and Esc. It reuses the existing sidebar and the worker's forward action. |
| Audit fix | Reply previews outside the page | Leave the generic placeholder; load a whole extra history page | Batch-fetch up to 32 missing targets with `messages.getMessages` and carry sender/text into `ReplyPreview`; in-page targets still win. |
| Audit fix | Local settings panel | Keep `OpenSettings` as a toast; build a full settings screen | A header gear opens a compact panel for font scale, Enter-to-send, unread counters, cache and logout, persisted through the existing preferences writer. |
| Audit fix | Honor `LayoutConfig` | Delete the unused fields | `panel_order` and `rail_side` drive the row, `archive_in_rail` filters the rail and `composer_min_height` sets the empty composer base. Top/bottom rails have no horizontal layout yet and fall back to the matching left/right edge. |
| Audit fix | Avatar handle cache | Rebuild `image::Handle` per frame; cache inside the model | A UI-thread cache keyed by the `Arc<RasterImage>` allocation keeps the strong reference, so a handle id cannot alias a different image and textures are uploaded once. |
| P0 fix | Read cursor could move backwards | Store only the pending id; keep a set of in-flight chats | Track the in-flight id per chat and ignore targets at or below `max(in-flight, pending)`, so a lower message can never be sent after a higher one. |
| P0 fix | The worker awaited read RPCs inline | Keep awaiting; spawn a task | Route open-chat and live-message reads through `ReadQueue` and a spawned task, so a read RPC no longer blocks the single-writer loop. The local badge is still cleared optimistically; gating it on server confirmation remains an owner decision. |
| P0 fix | `HISTORY_CAP` was only a page size | Bound in the worker; bound in `State` | Enforce the cap in `State` on every history snapshot and live upsert: keep the newest rows for a fresh page or update, keep the older page when prepending, and never drop unsent rows. The offline stress workload raises the cap explicitly. |
| P0 fix | `tg-core` markup and the `tg-app` parser disagreed | Change the core markup; parse the existing subset | Parse the exact subset the core emits (backslash escapes, `<u>`, `<font>`) in one linear pass instead of the old quadratic scanner, so underline/spoiler and escaped markers render correctly. |
| P0 fix | Logout reset appearance settings | Reload from disk; preserve in memory | Keep `Settings` across `Delta::SignedOut` so font scale, Enter-to-send and unread counters do not revert until the next restart. |
| TDLib migration | Full-feature goal vs pure-Rust protocol stack | Stay on grammers; rewrite TDLib in Rust; use TDLib through `tdlib-rs` | Use TDLib through `tdlib-rs` behind `TgClient` (ADR 0009). The spike proved `tdjson` runs on Windows with no C++ toolchain. Trade-off: a larger binary and memory, and TDLib owns the session and cache; in exchange the protocol surface is the official one. grammers stays until parity. |
| TDLib backend | How to run both stacks during the migration | Replace grammers immediately; compile-time feature; two binaries | `TG_BACKEND=tdlib` selects the TDLib adapter at runtime; the default stays grammers until the owner verifies TDLib live. One binary, no feature matrix. |
| TDLib folders | TDLib custom folder ids start at 1, but the app reserves 0 (All) and 1 (Archived) | Renumber the app's reserved ids; merge archive into folder 1 | Custom folders are exposed as `1000 + TDLib id`, so folder badges and archive filtering never collide. Archive is a chat list, not a folder, and stays the reserved id 1. |
| TDLib reconnects | Every reconnect created a new TDLib client on the same database directory | Let TDLib fail on the lock; delete the database on retry | Reuse one process-wide client for reconnects; after a logout (TDLib closes the client) the next connect creates a fresh one. The database lock is never taken twice. |
| TDLib adapter placement | ADR sketch put `TdTg` in td-core, but the `TgClient` trait and app model live in tg-app (dependency cycle) and the mappings carry app policy | Move trait/model to a new crate; keep adapter in tg-app | Adapter stays in tg-app (`td_real`/`td_live`/`td_markup`) behind the unchanged `TgClient`/`LiveEvent` seam; td-core is transport+auth. `tdlib_rs` containment in the three td-* modules is a grep-verifiable invariant. Revisit on grammers removal, td-core reuse outside tg-app, or new feature classes (calls/topics). |
| ADR 0010 (2026-12-10) | Default backend flip and grammers retirement gate | Keep “until parity” wording; flip by parity judgement | TDLib is the sole development backend and the default; grammers is frozen (fixes only). Retirement is gated by the numeric live-smoke criteria recorded in PROGRESS.md (7 criteria incl. launch→dialogs and measured GUI memory), not by a parity judgement. |
| ADR 0011 (2026-12-11) | Renderer default measured too heavy under wgpu | Tune wgpu; pin DX12 only; tiny-skia default | tiny-skia is the default (`Auto` resolves to it); wgpu stays opt-in (env/preference, DX12-pinned on Windows when unset). The ≤150 MB rule in that ADR decided the renderer, not the product memory budget. |
| STOR-2 (2026-12-11) | TDLib `files/` unbounded (3.2 GiB measured) | Startup-only optimize; TTL-only; typed setOption (unverified) | Persisted `storage_limit` (500 MiB/1 GiB default/2/5 GiB); periodic `optimizeStorage` via pure `storage_plan` (14-day idle threshold in seconds, one-hour immunity). Manual cleanup requests immediate removal of eligible files. Exemptions can leave usage above target. See [cache policy](../STORAGE.md). |
| Plaintext at rest (2026-12-11) | `database_encryption_key = ""` leaves db/files unencrypted | Require a key now; migrate existing db | **Accepted owner decision:** keep plaintext for this personal client; protection is the Windows user account. Key adoption/migration remains unverified and out of scope. |
| FINISH-1 order (2026-12-11) | v0.1 finish path needed a fixed sequence | Agent picks next slice; BACKLOG-only order | Owner-approved list 0–10 in ROADMAP.md/BACKLOG.md: 0 crash/avatar (done), 1 STOR-2 (done), 2 PACK-1, 3 UI parity, 4 RX-4 picker, 5 text selection, 6 JumpTo anchoring, 7 About/diagnostics, 8 notifications/tray (ADR first), 9 keyboard audit, 10 audit hygiene. |
| Vendor strategy (2026-12-11) | tdlib-rs generated panics + unpinned download (TDRS-1 option B) | Full fork (C); own FFI binding (D) | **B-lite:** keep vendored 1.4.0 with local patches (gift.background removal, decode-error post-processing, observer hardening, SHA-256-pinned tdjson zip in a per-user cache, runtime version gate unless `TG_RS_ALLOW_TD_VERSION_MISMATCH=1`). Revisit D only on measured compile-cost evidence. |
| Owner direction (2026-12-12, recorded) | Product sequencing after parity work | Plugins first; TUI first; customization first | **Parity with familiar tdesktop behavior first**, then customization/TUI. tg-rs is an independent client, not a fork. Plugins are deferred (skipped); a TUI frontend only after the `tg-app` seam is proven by the GUI; customization only after parity. Publication only after MVP gates. |
| Launch timing (2026-12-16) | A starting client costs about a second more on wgpu than on tiny-skia | Change the renderer default; drop wgpu; keep both | **Keep both backends compiled and the stored preference with the owner.** The `Auto` default stays tiny-skia (ADR 0011) — release `--mock`, process start to a visible window: 433–449 ms tiny-skia against 1671–1735 ms wgpu/`dx12`. The owner keeps wgpu because tiny-skia cannot keep up while dragging over adjacent messages (the context menu starts to go black) and lags on send, so the start-up saving is not worth the interaction cost on that machine. A `gl` backend pin is a deferred experiment in [IDEAS.md](../IDEAS.md), own branch, owner review. |
| tiny-skia popup corruption (2026-12-17) | Upstream `iced_tiny_skia` 0.14.1 draws shadows unclipped and excludes the shadow halo from quad damage, so partial redraws saturate bubble/card shadows to black | Make wgpu the default; document; patch the vendored crate | **Vendor `iced_tiny_skia` 0.14.1 and patch it on branch `fix/tiny-skia-damage` (owner choice).** Clip the shadow pixmap in `draw_quad` and include the shadow halo in `Layer::damage`; incremental damage is kept (full-frame redraw was rejected: ~2× CPU per hover step). Owner reviews the branch diff before merge (risky zone); `vendor/README.md` carries the patch list and checksum. |

## Proxy recovery

TDLib owns credentials and reconnection. Preferences store the selected
route, IPv6 preference and auto-switch flag per database. A failed probe
while disconnected permits switching to the lowest-latency available
registered proxy in custom mode. With no candidate, retry after 15 seconds.
Windows mode reads the user's manual configuration on selection and launch.
PAC-only configurations report an error. Direct routing requires an explicit
choice when a saved proxy cannot be restored.

## Release startup experiment

The optional [Cargo config](../../tools/release-fat.toml) isolates the
owner-requested fat LTO experiment. `panic = "abort"` bypasses both
`td_core`'s forwarding thread panic guard and its task-based decode error
handling. Keep unwinding in the shipping profile. Mock startup exercises
the UI only and cannot establish TDLib decoder resilience.

LP-3 (2026-12-17): the shipping `[profile.release]` now uses `lto = "fat"`
and `strip = true` (no `abort`). Measured release `--mock`, warm:
tiny-skia 420 ms median window (baseline 433–449), binary 44.7 MB against
47.0 MB, build about 2.7× longer; wgpu `dx12` unchanged within noise.
Evidence in [PROGRESS.md](../PROGRESS.md) 2026-12-17 10:27.

## Context menu rendering

The Iced stack keeps the feed mounted. A passive widget samples window
coordinates on clicks before scroll translation. This uses Iced's `advanced`
feature and avoids publishing every pointer move. Each embedded PNG variant
keeps one lazy handle so the renderer can reuse its image cache.

## OWNER DECISIONs settled 2026-12-12 (owner delegated, agent-recommended)

| Question | Decision | Rationale |
| --- | --- | --- |
| License text | **GPL-3.0-or-later** (keep declared text; LICENSE/NOTICE unchanged) | Owner leans or-later; it matches the declared project text and Cargo metadata. Ported tdesktop code stays under its own GPLv3 + OpenSSL-exception terms via PORTING/NOTICE citations — no relicensing claim is made over upstream code. |
| Numeric memory budget | **Private Working Set ≤200 MB**, release GUI, after-scroll scenario, default renderer (WMI `WorkingSetPrivate`) | The PROGRESS proposal: reachable under tiny-skia (66 MB Private idle measured; wgpu 309–310 MB was the outlier that ADR 0011 already removed as default). ADR 0011's ≤150 MB was a renderer-selection rule; BACKLOG “measured +20%” stays rejected as a rubber stamp. After-scroll sample still Manual-pending. |
| Consolidate Windows unsafe into a `windows` module | **Defer** — keep links/mem/taskbar as-is now | No churn without a forcing slice. Revisit when the notifications/tray slice adds new unsafe surface; consolidate then, in that slice. |
| Typed `setOption` storage optimizer | **Research only; keep periodic `optimizeStorage`** | No documented option proven in the pinned schema (STOR-1 §2/§6D). Adopt only if proven against tdjson 1.8.61 with a fixture; periodic plan stands meanwhile. |
| RX-4 precheck | **Build the picker in FINISH-1 item 4** on `getMessageAvailableReactions` via `td_core::call` | Schema function exists at the pin; refusal path stays RX-3 rollback + toast. Live error codes Manual-pending. Fallback if the call fails: existing chips/👍 behavior, no picker crash. |
| Notifications / tray / start-minimized | **ADR 0012 (accepted 2026-12-12), phased:** phase 1 start-minimized env opt-in implemented (`window::minimize` after login, once); phase 2 tray+balloons via existing `windows` crate only, owner-verified live — no blind unsafe, no new dependency | ADR 0012, ROADMAP FINISH-1 item 8 |
| TDRS-1 fuller B/C/D | **Stay B-lite** | Revisit D only if `cargo build --release --timings` proves codegen dominates. |
| Release split (MVP §4 remainder) | **Keep v0.1/v0.2/v0.3+ as written** (agent-recommended, owner to confirm at v0.1 exit) | The split already matches FINISH-1 sequencing; reopening it would reorder owner-approved work. |
| Design port track (2026-12-13) | Converge on the familiar Telegram Desktop interface by porting the original module-by-module under our Iced architecture (palette/metrics/assets/algorithms/widget specs transfer; Qt code itself does not), ahead of Phase B/C features | Owner direction "do all tracks, I will look later" (2026-12-13). Full plan and feasibility in DESIGN.md §«Corrected port plan»; provenance per slice in PORTING.md. |
| Light theme (2026-12-13) | Ship the day-blue light theme now (Settings toggle, dark remains default) instead of deferring it to Phase C | The palette generator (port 0.1) made day tokens cheap and verifiable; owner directed all tracks in one pass. |
| Tray phase 2 sequencing (2026-12-13) | Implement ADR 0012 phase 2 now, owner live verification after, overriding the ADR's verify-first sequencing | Owner explicitly deferred review ("I will look later, continue"). Unsafe stays per-file with SAFETY comments; the deferred windows-module consolidation stays deferred (tray follows the same pattern). |

No OWNER DECISIONs remain open from the docs-polish-2 list. New ones
arising in slices are recorded here when the owner settles them.

## Static sticker previews (2026-12-26)

Use TDLib's still thumbnails for TGS and WebM in the feed. This keeps the
existing decoder and avoids downloading animated originals for previews.
The thumbnail may be smaller than the display slot. Keep full-resolution
WebP stickers and show the sticker emoji when no raster is available.
Playback and its dependencies remain a separate decision.

With auto-download off, decode local sticker previews one file at a time.
Queued rows sharing a file share the resulting raster. Clear this work on
selection change, logout or cache clear. An evicted file remains eligible
for download when enabled; a corrupt preview keeps its fallback.

With auto-download on, one file completion supplies a shared preview raster
to all waiting rows. Keep up to one history window of distinct rows per
file, dropping the oldest request on overflow. A full photo and an avatar
use separate sizes and each keeps its latest target. This bounds the queue
per file without a persistent raster cache.

Preview and avatar requests are independent within a batch. Continue after
a failed start, keep the existing request limits and report at most one
error per batch. This avoids both missing later images and repeated toasts.

## Linux debug launch (2026-12-30)

Cargo supplies library search paths to child processes. A linker argument
from a library build script does not reach a separate executable target.
On Linux the root package depends directly on `td-core` for Cargo `links`
metadata. The root build script sets the executable's `$ORIGIN`-relative
RUNPATH to the [verified bundle](../TDLIB_RS_VENDOR.md#linux-x86-64-archive)
in the same profile directory. Keep that tree together. A standalone package
will need its own layout. Hide both tray switches until the platform has a
tray implementation; keep existing preferences portable.

## Graphics API selection (2026-12-28)

Owner direction: make the [wgpu API selectable](../ROADMAP.md#graphics-api-selection)
on Windows and require it for Linux. Driver compatibility varies by machine.
Keep a software recovery path and one Iced interface. [ADR 0011](../adr/0011-renderer-backend.md)
still governs defaults. Hardware video decoding is a separate decision.

Use Iced's ordered compositor list for recovery in one process. This covers
initialization errors; it cannot recover a driver crash. Query the running
compositor through Iced's `sysinfo` feature after the window opens. Keep
only backend and adapter in the UI. Enable Iced X11 and Wayland on Linux.

## Saved Messages identity (2026-12-28)

Resolve the [private peer](../tdlib-cookbook.md#chats-history-folders-tg-appsrctd_realrs)
in `State` when either the account or the dialog arrives. This keeps the
initial list independent of profile loading and uses the same rule for later
pages and replacements. The drawer and local search use loaded dialogs only.
The English interface keeps “Saved Messages”; search also accepts “Избранное”.

## Outgoing message identity (2026-12-29)

Use the send token within a chat and the confirmed server id to replace a
placeholder. Preserve server content and decoded previews. Two identical
sends can be intentional. Text, timestamps and filenames cannot prove identity.

While a chat has a pending send, the [worker](../../crates/tg-app/src/worker/outgoing.rs)
holds up to 64 ambiguous outgoing rows across chats for two seconds. A match
consumes the row. Unmatched rows become visible when the chat's sends settle
or the wait expires. This can delay another device's outgoing post. Late
confirmation or a full queue can still expose a temporary duplicate until
confirmation. The worker also remembers the last 500 registered temporary
ids and send tokens by chat to filter stale pending or failed copies.
The bridge keeps full mapped success messages in its existing early-ACK
queue. A separate window of 64 deleted ids for ten seconds handles a
deletion before registration without displacing early acknowledgements.

## Measured feed window (2026-12-31)

Keep Iced's native bottom anchor and scrollbar. Build a keyed window with
540 logical pixels of overscan and refill at 180. Use estimates outside it;
reuse measured heights across history revisions by message ID and estimate
until width, font scale or chat changes. Keep group neighbours and quote
lookup in the full history. Measure the jump target and its lower neighbours
before setting an absolute offset. The scroll extent can change as unseen
rows are measured. Only relevant avatar deliveries invalidate the window.

For tiny-skia, [combine dense damage](../../vendor/README.md#local-patch)
to avoid replaying the same layers for many rectangles on a scroll. Keep
incremental drawing for sparse damage and ordinary hover changes. The
thresholds reflect the [Windows mock workload](../MEMORY.md#windows-feed-comparison).

## Feed preview budget (2026-12-31)

Keep up to 40 MiB of decoded RGBA for sent and read history rows across all
chats. This fits twenty square 720 px images; speculative history fetches
start up to eight previews. Charge shared pixels once and retain the most
recently delivered or viewed images first. Evict pixels only, keeping the
row, dimensions and file path available for reload. A visible placeholder
can request a preview subject to the existing automatic download policy.
Unsent and failed rows keep their retry data. Avatars, picker, full viewer,
in-flight deltas, renderer resources and the disk cache are separate.

## Shared image pixels (2026-12-31)

Give Iced the immutable RGBA allocation through `Bytes::from_owner`. Keep
only a weak raster reference and the renderer ID for plain feed images. The
weak reference prevents address reuse without keeping pixels alive. Clipboard,
QR and full-size viewer handles bypass the ID cache. Circular avatars still
need a separate alpha-masked buffer.

## Telegram proxy invitations (2026-12-31)

Recognize Telegram proxy links before external dispatch. Malformed invitations
stay local. Use the proxy editor's validation and present a read-only endpoint
with an explicit Connect action, since adding a proxy also enables it. Do not
print the URL, username, password or secret in the dialog or click diagnostics.

## Feed layout (2026-12-30)

Use the current feed and pinned snapshot for reply thumbnails and pin excerpts.
This avoids extra downloads and keeps the same media policy as the original.
Reserve space for fixed-size footer widgets independently of body scale. Keep
the full date on day separators even when a narrow channel post shows only time.
Documents use the extension allowlist. Linux hands one absolute file argument
to `xdg-open` on a blocking thread after an explicit click.

## Profile panel (2026-12-30)

Keep one higher-resolution portrait for the selected peer. A separate worker
task can finish after the text arrives. Close, selection and cache clearing
discard the job. Keep the small avatar as fallback. Read-only editors allow
partial selection and copying links without opening them. Use an overlay
when docking would leave less than 320 logical pixels for the conversation.

## Experimental Windows XP x64 package (2026-12-30)

Keep NT 5.2 compatibility in the [packaging tools](../../tools/xp/build.ps1).
Link the client and pinned TDLib archives with YY-Thunks and VC-LTL. Ship
runtime DLLs alongside the client. Route the two COM allocator imports from
windows-rs to their original ole32 exports in the unsigned package copy.
Reject any additional combase imports. No system file replacement. Use ASCII
or Punycode hosts when the OS lacks IDN conversion. The NSIS installer runs
under WOW64 and offers an offline demo. Static import checks cover loader
dependencies; VM testing is still required for dynamically resolved APIs,
threading, fonts, rendering and network behavior.

## Sign-in shortcuts (2026-12-30)

Use the existing proxy editor once TDLib has accepted its parameters. Keep
startup retries available if a saved route prevents initialization. The worker
reads the adapter's route once at construction so loading dialogs preserves
changes made during sign-in. An explicit route selection clears the temporary
retry override.

Start the same executable with `--mock` in a separate process to isolate
sample data from the active transport, events and drafts. Close the sign-in
window after a successful spawn. A failed spawn keeps the form available.

## Cache size checks (2026-12-30)

Use TDLib's approximate total between [scheduled sweeps](../STORAGE.md).
Limit threshold-triggered sweeps to one per hour because protected files
can keep the total high. The worker runs one storage job at a time:
overlapping `optimizeStorage` calls can cancel each other. Queue a single
manual clear behind an active job so other actions can still run.

## Feed downloads (2026-12-30)

Reserve automatic requests for still previews. A whole attachment used to
consume a preview slot and disk space even if the user never opened it.
Check the selected row in the worker and the fresh message type in TDLib.
Combine bounded prefetch with a visibility notification for photos because
scroll estimates based on uniform rows can miss tall or mixed content.
Keep [cleanup](../STORAGE.md) inside TDLib so its file index stays valid.

Keep the current [icon loading](../ARCHITECTURE.md#invariants-verified-in-code-2026-12-13)
until profiling shows a benefit from an atlas. The generated PNGs total
about 101 KiB compressed and already share lazy handles per variant. The
editable SVGs preserve scaling and theme tinting. A raster atlas would
need cropping and scaling checks on both renderers.

## Sticker picker files (2026-12-30)

Apply the saved media policy before requesting initial history. Keep file
IDs in the sticker catalogue because local paths can change during the
session. Prefer a small still for the grid, keep the original for sending
and use [the same decoder](../tdlib-cookbook.md#sticker-previews) for both
renderers. A manual load with auto-download off covers one grid window.

## Clipboard photos (2026-12-29)

The composer keeps a private preview until explicit confirmation. Preserve
the draft separately and discard delayed clipboard reads after selection
changes. Encode off the UI thread using the existing image crate. Create a
unique upload file only on Send. Release it on a terminal result and keep
the encoded bytes in the worker for a failed send's retry. Cleanup is best
effort; a crash can leave a temporary file. Retry data does not survive a
worker restart. The optional caption belongs to the pending photo until
confirmation. Keep it on the outgoing row for retry. Sending or cancelling
a photo leaves the chat draft untouched.

## OWNER DECISION settled 2026-12-16

| Question | Decision | Rationale |
| --- | --- | --- |
| Maintained manual test checklist | **Retire it.** The owner runs the client, uses it normally and reports defects; results go to PROGRESS.md. The old checklist stays as history in `docs/history/MANUAL_TESTS.md`. | The checklist duplicated what normal use shows and drifted from the code; owner direction 2026-12-16 ("I open it, see how it works, and write what is wrong"). |

## OWNER DECISIONs open (recorded 2026-12-13, docs-polish-3)

| Question | Proposed (agent) | Why open |
| --- | --- | --- |
| Consolidate Windows unsafe into one `windows` module | Revisit now that tray added a fourth site (links/mem/taskbar/tray) | Deferred 2026-12-12 "until tray adds surface" — tray has landed; consolidation is churn without a forcing slice, so the owner decides |
| Self-built tdjson upgrade (review option C) | Only if a pinned-schema gap forces it | crates.io tdlib-rs latest = vendored 1.4.0; upgrade path is a self-built tdjson 1.8.61+ (supply-chain + build burden) |
| Dep policy for Phase B playback | Decide per-crate like `qrcode` (audio playback, Lottie/tgs decode) | Allowed-stack whitelist has no audio/Lottie crates; animated stickers + in-app voice/video playback are blocked on this |
| Emoji sprite port go/no-go | Defer — system-font emoji renders today | Sprite slicing is data work with low visual delta (DESIGN Track 4) |
| Light-theme wallpaper | Optional; flat color today | Owner screenshots prove flat night bg; day doodle/nebula is a taste call, not a parity gap |

Remaining visual gaps (not decisions, tracked in DESIGN.md):
protruding bubble-tail tip, groups/channels verified badge (full-info
calls), shared-media profile section, message-menu dropdown port
(Track 1.4), service pills, day wallpaper.
