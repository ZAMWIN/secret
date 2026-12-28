# Roadmap

The single source of truth for readiness is [MVP.md](MVP.md): named releases
v0.1 (daily driver), v0.2 (media) and v0.3 and later, with their gates. This
file records slice history and item sources. Work is ordered by
[BACKLOG.md](BACKLOG.md), not by this file.

## Product direction

Aim for everyday Telegram Desktop coverage on Windows. A future Linux release
requires [graphics API selection](#graphics-api-selection). Track individual
workflows and gaps in the [feature comparison](FEATURE_PARITY.md). Keep
media and other expensive components lazy. Recheck the [memory budget](MVP.md#3-usability-and-resource-budgets)
with the relevant feature in use.

| Planning milestone | Scope |
| --- | --- |
| v0.1 | Daily use: messaging, navigation, recovery and live verification |
| v0.2 | In-app media: stickers, voice, round video, audio, video and GIFs |
| v0.3 | Compose and message tools: formatting, quotes, polls, albums and scheduling |
| v0.4 | Groups, channels, discussions, topics and moderation |
| v0.5 | Accounts, contacts, privacy, active sessions and security |
| v0.6 | Bots, Mini Apps, custom emoji, Premium, gifts and stories |
| v0.7 | Calls, group video and screen sharing |
| v0.8 | Languages, themes, shortcuts and preferences |
| v0.9 | Repeat the comparison against a named Desktop revision and review remaining gaps |
| v1.0 | Reliability, resource use, installer, updates and release verification |

These are planning targets. Release requirements stay in [MVP.md](MVP.md);
the older phases below record implementation history.

## Message and media fix plan

Owner approved this order on 2026-12-28. See the [screenshot report](#message-display-and-media-report)
for additional cases. Use TDLib fixtures and `MockTg` first. For
changes to the update stream, stop after the failing tests for owner review.

1. **One row per send.** Extend the existing `state.rs` and `worker.rs` tests
   through the deltas consumed by the UI. Count send calls and visible rows
   separately. Replay the optimistic row, TDLib local response, live message,
   success or failure and history reload in different orders. Include delayed
   acknowledgements after a chat switch, reconnect, retry, photos and stickers.
   Check each step for temporary doubles as well as the final state. Reconcile
   by chat, send token and TDLib local-to-server mapping. Never merge on text,
   timestamp or shared file. One send must settle on one server row with its
   media intact; two deliberate identical sends must remain two.
2. **Photo previews.** Reproduce a missing inline image while the full viewer
   works. Trace preview selection, queueing, file completion, decode, delivery
   to the current row and feed refresh. Cover cached and remote photos,
   auto-download on/off, shared files, outgoing ID replacement, scrolling,
   chat switches, failed starts and bad bytes. `feed.rs` currently labels any
   photo without a raster as loading. Show progress only for active work;
   provide a manual load or retry when appropriate. An available preview
   should appear without opening the viewer. Keep full-size opening independent
   and avoid downloading the original just to fill the feed.
3. **Sticker images in messages.** Check the same incoming, outgoing and
   reloaded sticker with and without a local file. Follow the existing
   [static preview rules](decisions/DECISIONS.md#static-sticker-previews-2026-12-26):
   WebP original or a usable still thumbnail for TGS/WebM. Preserve aspect
   ratio and alpha. Draw standalone stickers directly on the chat background,
   with readable time and status, preserving replies and context actions.
   Keep a compact fallback when no usable image is available. Ordinary emoji
   messages stay distinct. Animation still needs separate dependency approval.
4. **Floating picker.** Move `emoji_panel` out of the composer layout into
   a layer above the conversation. Align the panel to the right edge of the
   chat, anchored to the smiley button.
   Keep Emoji, Stickers and GIFs tabs. Clamp to the chat bounds on resize;
   scroll inside the panel. Opening and closing must preserve feed position,
   composer height, draft and focus. Close on Escape, outside click or chat
   switch; prevent clicks from reaching covered messages. Use a bounded,
    lazy grid of sticker previews instead of the current emoji-only buttons.
    Two stickers sharing an emoji must show their own available images and
    send the selected original exactly once. The Arch tester reported that
    one click sends a sticker and closes the picker; the existing worker test
    expects this. Confirm with the owner whether a click should preview the
    sticker first and when the picker should close. Test the agreed behaviour
    for selection, send, dismissal and accidental duplicate clicks. GIF search,
    pack management and animated playback remain separate work.
5. **Paste an image into the composer.** Reproduce `Ctrl+V` with an actual
   clipboard image on Windows and Arch/Hyprland; distinguish image data from
   a copied path or URL. Preserve normal text paste. Stage the image as a
   photo in the selected chat, with a preview, Send and Cancel. Reuse the photo
   attachment path for the confirmed send. Test image-only and text-only
   clipboard contents, cancel, chat switch during clipboard read, and one
   send after confirmation. A late read must never attach to a different chat.
6. **Folder badges count chats.** The original rail summed message counts.
   Count each unread or manually marked unread chat once per matching folder
   across All Chats, Archived and custom folders. Preserve folder membership
   and mute filters. A chat with 100 unread messages contributes one; marking
   it read removes one. Preserve per-chat message badges and leave title and
   taskbar counters unchanged. Test manually marked chats, folder and archive
   moves, and read transitions. If the count depends on loaded dialogs, test
   partial loading and verify against TDLib before calling the total exact.

Manual-pending — owner checks sends in Saved Messages, scrolling and reopening
photos, the same stickers in both clients, and picker placement in narrow and
wide windows on tiny-skia and wgpu. Compare against the supplied screenshots
before claiming visual parity. Paste an image and plain text, cancel an image,
and verify folder badges against several chats with different message counts.

## Message display and media report

2026-12-28, Arch Linux / Hyprland. Manual-pending. Numbers refer to the
owner's attachments in order. These observations supplement the existing
[fix plan](#message-and-media-fix-plan); they do not set a new work order.
See [startup and chat responsiveness](MEMORY.md#arch-linux-and-hyprland-report)
for the accompanying performance report. Screenshots and raw logs are omitted.

| Capture | Observation and comparison to make |
| --- | --- |
| 1 | Missing glyph in formatted text. Compare ordinary Unicode, emoji and Telegram custom emoji with and without fallback fonts. The installed font set is unknown. |
| 2 | Poll reference. Compare the question, anonymity label, selected mark, percentage column, per-option counts, bars, wrapped answers and total votes. The exact fault was unspecified. |
| 3 | Channel date wraps above the time beside the view count. Keep the footer legible on short posts. Investigate `Unsupported message` separately: distinguish TDLib `messageUnsupported` from a known type the client fails to render. |
| 4 | Two identical outgoing rows, with time/status extending past the bubble edge. Check temporary and persistent copies separately from footer overflow. A screenshot alone cannot establish the number of sends. |
| 5–6 | Client and Desktop comparison: the pinned-message event sits in the centre of the full pane. Keep day separators distinct; align the event with the message column and include actor, pinned excerpt and time. Compare sender truncation, role badge, link preview and reply thumbnails too. |
| 7 | The photo viewer is a dimmed in-app overlay. Compare a separately movable viewer window and the requested background blur. Check focus, close and movement between displays. The dialog pictured inside the photo is image content. |
| 8 | `.plugin` documents show a play icon and “open in player”. The file tile uses the same label as media even when the path allowlist blocks opening. Offer document actions without executing plugins. Separately, allowed media also fails to open on Linux: `links.rs` has a non-Windows stub for external dispatch. |
| 9 | Recognize Telegram SOCKS and proxy links and offer a configuration preview with confirm/cancel. Never auto-connect or log the link or credentials. |
| 10–11 | Standalone sticker has a surrounding bubble; a captioned screenshot shows nested borders. Check sticker and photo padding independently, preserving borders already present in the source pixels. |
| 12–13 | Reply comparison: generic self label and text-only quote versus the sender's display name, media thumbnail and caption in Desktop. Preserve navigation to the original. |
| 14–15 | A tall narrow image leaves a large empty area beside it. Compare caption wrapping and bubble width with a wide image, which looks correct. A short message with a heart reaction leaves excess space before the timestamp. Capture 14 also illustrates the folder badge issue in step 6. |
| 16 | `Fit` resets the displayed zoom to 100%. The current multiplier is relative to `Contain`. Distinguish fit-to-viewport from actual pixel size and test resize, small images and large images. |
| 17 | Public channel posts lack a comments entry point. Compare posts with a linked discussion, zero replies and comments disabled. Check count, thread opening and return to the post. |
| 18 | Group profile avatar looks pixelated. The panel displays the 40 px sidebar raster at 112 logical pixels. Check a higher-resolution profile image at different display scales while keeping sidebar thumbnails small. |

The same report requests the Emoji / Stickers / GIFs panel on the right
(step 4). Click-to-send and dismissal behaviour remain open.

### Profile panel follow-up

2026-12-28, second pair of captures. Manual-pending.

1. **Actions by chat type.** The Desktop group profile has no `Message`
   button. In tg-rs the shared panel shows it for private chats, groups,
   channels and Saved Messages. `ProfileMessage` closes the panel and focuses
   the current composer. Compare available actions by chat type and posting
   permissions. Omit the redundant button on group profiles and check channels
   separately, including read-only channels.
2. **Selectable profile text.** The owner could not select or copy profile
   values. The panel renders plain text. Check selection and copying of the
   display name, username, phone number, bio and links, including wrapped text.
   Copying a link must leave it unopened. Use synthetic values for tests.

## Graphics API selection

**Implemented in Settings → Performance; required for Linux.** One Iced UI
supports both renderers. Linux runtime checks are Manual-pending.

1. **Renderer:** Auto (tiny-skia), tiny-skia or wgpu. Only wgpu shows the API picker.
2. **Graphics API:** API Auto keeps Windows DX12 and lets wgpu select on Linux.
   The client saves both choices separately and applies them on restart.
3. **Diagnostics and recovery:** Performance and About show the active renderer,
   API and adapter. If wgpu initialization returns an error, Iced tries tiny-skia
   in the same process. Performance explains the fallback. The saved choice stays editable.

| Platform | wgpu choices |
| --- | --- |
| Windows | Auto, Vulkan, DirectX 12, OpenGL (`gl`) |
| Linux | Auto, Vulkan, OpenGL (`gl`) |

Use the same scrolling, sticker and video scenarios to compare frame times
and input responsiveness across available APIs as playback lands. Keep
startup timing separate. See the [Linux release checks](MVP.md#linux-graphics)
and [current defaults](adr/0011-renderer-backend.md).

## Arch Linux and Hyprland follow-up

External tester report, 2026-12-28. Use a separate Linux track for platform and
packaging work. Clipboard and folder fixes are in the
[message and media fix plan](#message-and-media-fix-plan).

1. **TDLib archive.** The local workaround added a SHA-256 entry for an
   x86-64 Linux tdjson 1.8.61 zip, then replaced the digest. The submitted
   download URL points to the GitHub homepage. Identify the actual release
   asset and verify the archive and digest against a trusted source before
   adding the Linux pin. Preserve the existing Windows pin and verification.
2. **Direct launch.** The tester reported that `./target/debug/tg-rs --mock`
   could not load `libtdjson.so.1.8.61`. Check the extracted files and symlinks,
   SONAME, `NEEDED` and `RUNPATH` on the final executable, and transitive
   dependencies. Compare `cargo run` with direct execution. Verify that the
   documented Linux debug build launches from a clean shell without a manual
   `LD_LIBRARY_PATH` or copying a library into a system directory.
3. **Preferences and renderer.** `--mock` currently skips preference writes.
   Use a temporary preferences directory for save and restart tests without a
   Telegram session. Verify the saved renderer and API separately from the
   active renderer, API and adapter after restart. Preferences currently live
   under `$XDG_DATA_HOME/tg-rs` (default `~/.local/share/tg-rs`). If the owner
   approves moving them to `$XDG_CONFIG_HOME/tg-rs` (default `~/.config/tg-rs`),
   read existing preferences during migration, give an existing config file
   precedence, retain atomic writes and leave drafts, sessions and cache in place.
4. **Platform controls and layout.** The tray option is visible while the
   Linux tray stub installs no icon. Hide or disable the option until Linux
   support exists and confirm the window remains accessible without a tray.
   Reproduce the reported click-induced jump on Hyprland and identify the
   affected control. For the picker, verify that opening, closing and changing
   tabs keep the trigger, composer and feed in place. Treat saved window
   geometry as a request on Wayland; test tiled and floating windows with the
   size and position Hyprland actually assigns. Check display resolution and
   scaling separately from window size. Keep Windows behaviour intact.
5. **Linux distribution (OWNER DECISION).** Choose one cross-distribution
   format for the first Linux release: AppImage or Flatpak. The tester
   recommended these to avoid maintaining separate packages and repositories
   for each distribution. Compare pinned TDLib loading, desktop integration,
   Wayland clipboard and file access, GPU support and update maintenance.
   Verify the chosen package on Arch/Hyprland and a second Linux distribution
   without a developer toolchain or manual library paths. Package builds and
   publication wait for approval.

Keep shareable logs and test reports anonymous at the point of writing. Record
platform, build, renderer/API, relevant versions, error class and reproduction
steps. Use placeholders for paths and strip usernames, hostnames, account and
chat identifiers, message content and credentials. Exercise failure paths with
synthetic values and verify those values stay out of the output.

Manual-pending — rerun the direct mock launch, restart with a saved wgpu
choice, and check the picker, tray controls and window geometry on Arch Linux
with Hyprland. See the [Linux graphics matrix](MVP.md#linux-graphics).

## Protocol decision (ADR 0009 → 0010/0011)

The owner chose TDLib as the protocol layer (ADR 0009, 2026-12-08), reached
from Rust through vendored `tdlib-rs` in `crates/td-core` (transport) with
the adapter in `tg-app`. ADR 0010 (accepted 2026-12-10) makes TDLib the
**sole development backend and the default**; grammers is a **frozen
escape hatch** (`TG_BACKEND=grammers`, fixes only) that retires only after
the ADR 0010 live-smoke gate passes — not “until parity” (parity is no
longer the gate; the numeric live-smoke gate is). ADR 0011 (2026-12-11)
makes tiny-skia the default renderer (≤150 MB keep-default rule; wgpu
opt-in). The interface stays English-only for now.

Live checks are done by the owner by running the client. Results and the
`Manual-pending` lines are recorded in [PROGRESS.md](PROGRESS.md), not in a
separate checklist. Automated gates remain
`cargo fmt --all -- --check`, strict Clippy, `cargo test --all` and rustdoc.

## Phase A — native Iced client (current)

| Stage | Slice | Exit criterion |
| --- | --- | --- |
| S0 | Foundation | Iced 0.14 pin, `slint-version` archive, GPLv3, skills/icons, regenerated docs and ADRs |
| S1 | Layout core + harness | Hidden harness green; workspace scaffold; layout-core extracted |
| S2 | App core v2 | Single-writer Worker, MockTg, action priority, optimistic send, `--mock` |
| S3 | Iced shell | Dark tokens, rail/icons, sidebar D1–D7, header, statuses, window/config persistence |
| S4 | Feed | Virtualisation, height cache, bubbles/entities/grouping/dates, anchored paging, 10k stress |
| S5 | Composer | Auto-grow, keyboard, optimistic send/edit/reply, drafts, typing, emoji |
| S6 | Menus and actions | Context menus, confirm delete, copy, forward picker, dialog actions |
| S7 | Organisation | Server folders, archive, pinned per folder, unread `(N)` and taskbar 9+ |
| S8 | Search | In-chat + global, debounce, merged results, jump/highlight |
| S9 | Media | Photo download/LRU/lightbox/upload, static stickers, emoji fallback |
| S10 | Profiles/settings/login | Profile panel, settings, font scale, clear cache, logout, GUI login |
| S11 | Performance | Bounded caches, 10k/1k stress, RSS report, before/after table |
| S12 | Delivery | Remove legacy Slint and flag, final scan, `MANUAL_TESTS.md`, `FINAL_REPORT.md`, clean tree |

## v0.1 finish list (owner-approved 2026-12-11)

The end line for v0.1 "daily driver" (see [MVP.md](MVP.md)). Work proceeds
top to bottom; [BACKLOG.md](BACKLOG.md) carries the same order.
Interface parity with the original Telegram Desktop screenshots supplied
by the owner (folder rail, main menu, emoji/sticker/GIF panel, dialog
rows) is part of the goal, not decoration.

0. Crash + square-avatar fix — **done** (`f250e2a`, recorded in PROGRESS):
   media renders only from decoded rasters (tiny-skia panics on bad image
   handles), avatars get a software circular mask.
1. STOR-2 — **done** (recorded in PROGRESS): cap the TDLib files directory
   (default 1 GiB target, periodic `optimizeStorage`; see
   [STORAGE.md](STORAGE.md)).
2. PACK-1 — **done**: release packaging script (`tools/package-release.ps1`,
   exe + DLLs beside it, FIRST_RUN, SHA256SUMS, clean-dir smoke verified:
   extracted zip, PATH without `~/.cargo/bin`, `--mock --smoke` exit 0).
   Next open item is 3 (UI parity pass).
3. UI parity pass — **done** (exact folder badge counts, bottom Edit,
   Emoji/Stickers/GIFs tabs, main-menu drawer with working actions only;
   dialog-row detail remains conditional on the owner's screenshot check).
   Next open item is 4 (RX-4 reaction picker).
4. Reaction picker via `getMessageAvailableReactions` (RX-4) — **done**
   (picker precheck + optimistic toggle with RX-3 rollback; live error
   codes Manual-pending, owner may verify on the test DC). Next open
   item is 5 (read-only text selection).
5. Read-only text selection overlay (iced `text_editor`) — **done**
   (message menu → Select text; edit actions dropped, selection/copy
   pass through). Next open item is 6 (JumpTo anchoring).
6. JumpTo anchoring by measured row heights — **done** (height-estimated
   anchoring mirroring `build_rows`; replaces the row-index fraction).
   Next open item is 7 (About/diagnostics screen).
7. About/diagnostics screen (versions, renderer, proxy route, directory
   sizes only) — **done** (drawer → About; git hash injected by the
   packaging script, `unknown` for plain `cargo run`). Next open item is
   8 (notifications/tray ADR).
8. System notifications + tray + start minimized — ADR first if new
   dependencies/unsafe are needed; do not implement blindly.
   **Phase 1 done** (ADR 0012: `TG_RS_START_MINIMIZED=1` minimizes once
   after login); **phase 2 implemented 2026-12-13** (tray icon +
   balloons, `crates/tg-ui/src/tray.rs`) under the owner's "all tracks,
   review later" direction; live verification Manual-pending (T17).
   Next open item is 9 (keyboard navigation audit).
9. Keyboard navigation audit against docs; implement listed shortcuts only.
   — **done** (documented set verified in code; Esc now also closes
   drawer/about; Ctrl+F and ↑ scope to the logged-in main view).
   Next open item is 10 (audit hygiene).
10. Audit hygiene: remaining open findings (A10, A13–A17, A19–A22 in
    [STATUS.md](STATUS.md)) — **done** (A10/A17/A19/A20/A21/A22 fixed in
    code; A13/A14 verified by re-reading the frozen scopes; A15 exercised
    by a shutdown test; A16 verified with bounded live paths). FINISH-1
    list complete **in code including ADR 0012 phase 2** (2026-12-13);
    remaining is the owner live-smoke gate and live verification of items 8-10 (Manual-pending).

Live smoke (owner, mutating checks only in Saved Messages) gates the
ADR 0010 grammers retirement; it is tracked as debt in BACKLOG.md, not
as a slice.

## Design port track (owner-directed 2026-12-13)

Owner direction: port the original Telegram Desktop design
module-by-module under our Iced architecture (feasibility analysis
and full slice plan in [DESIGN.md](DESIGN.md) §«Corrected port
plan»; provenance rules in [PORTING.md](../PORTING.md)). This
supersedes the M1–M5 modal ordering sketched earlier the same day.
Order, top to bottom; each slice carries a PORTING.md row, value-
pinning tests and an owner screenshot diff against the 7.5.3
night captures in `reference/`:

0. **Foundation** — palette generator (0.1, `colors.palette` +
   night theme → `theme.rs` check), own-profile data via `getMe`
   (0.2), tinted-icon pipeline from `Resources/icons` (0.3), real
   `bubble_tail` asset (0.4).
1. **lib_ui widget ports** — buttons, checkbox/toggle, sliders,
   dropdown menu reimplemented as Iced widgets with ported
   metrics/states.
2. **Screens by tdesktop module** — `window_main_menu` drawer
   completion, `dialogs` completion, `history`/`chat_helpers`
   (pinned bar, menus, composer), `settings/sections` multi-page
   modal (incl. proxy box), `info/profile` right column, `boxes`
   surfaces (confirm, forward restyle, About card).
3. **Folders manager** — `settings_folders` + chat-filters tabs:
   create/edit/delete/reorder from a modal (account-mutating,
   owner-live on test DC first).
4. **Gated extras** — emoji sprite data, Phase B media surfaces,
   light theme via the palette generator, Phase C items; tray
   (ADR 0012 phase 2) implemented 2026-12-13, live check Manual-pending.
   Status 2026-12-13 (owner: all tracks, review later): Tracks 0–3
   implemented (palette generator, `getMe`, icon pipeline, bubble
   tail; lib_ui controls; screens 2.1–2.6; folders manager), plus
   Track 4 light theme and tray phase 2. Remaining gated: emoji
   sprite slicing, Phase B media playback surfaces + animated
   stickers (dep-policy decision needed), Phase C majors. Live
   checks T14–T19 in MANUAL_TESTS.md are Manual-pending.
   Status 2026-12-13: light theme (`ThemePref` + day tokens via
   the palette generator) and tray/balloons (ADR 0012 phase 2)
   implemented, both Manual-pending live. Still open by decision:
   emoji sprite slicing (system-font emoji renders today; sprite
   port is data work with low visual delta), animated stickers and
   in-app voice/video playback (Phase B — blocked on dep policy:
   no audio/Lottie crates are in the allowed stack, needs an owner
   dep decision like `qrcode` got), multi-account / secret chats /
   calls / i18n / plugins (Phase C majors; calls additionally need
   a VoIP native library tdjson does not ship).

## Desktop and message handling (2026-12-14)

- `70fe054` — outgoing rows wait for acknowledgement, late acknowledgements
  preserve server order, retries retain upload and sticker routes. Rail,
  sidebar, composer, bubbles and confirmation layout updated.
- TDLib message summaries — all 93 client constructors in the pinned build
  have explicit mappings for history, dialogs, search and reply excerpts.
  Captionless attachments retain a label. Manual-pending (T21).
- Structured message cards — link previews, polls, quizzes, checklists and
  service events now keep protocol detail in the app snapshot. Poll voting and
  checklist task updates use typed TDLib calls and the mock covers their
  server-confirmed refresh. Manual-pending (T22).

## Profile photo and proxy settings (2026-12-15)

Phase A follow-up to design slices 2.5 and 2.4. Auto coverage uses MockTg
and typed fixtures. [Manual-pending checks](history/MANUAL_TESTS.md) cover the
owner screenshots and test-DC behaviour (T18, T23, T24).

1. **Profile photo.** The dock now follows the selected chat's circular
   112 px avatar. Initials remain until its own image arrives.
2. **Proxy settings.** The dialog lists distinct registered servers with
   measured delays, per-row menus and a fixed footer. It supports direct,
   manual Windows and custom routes, IPv6 preference and auto-switch.
3. **Add and edit proxy.** A separate dialog validates MTProto, SOCKS5
   and HTTP CONNECT. Address-only edits can keep saved credentials.
   Cancel and Esc discard edits.
4. **Connection behaviour.** Startup restores the saved route per database.
   The [recovery policy](decisions/DECISIONS.md#proxy-recovery) separates
   TDLib readiness from probe results and limits automatic switching to
   registered proxies in custom mode.

TDLib 1.8.61 supports MTProto, SOCKS5 and HTTP. **WEB** in the reference
editor needs a separate transport assessment. The HTTP `http_only` flag
does not implement Telegram Desktop's WEB protocol. Enable each option only
when the client can apply it.

## Release startup experiment (2026-12-15)

Use `cargo build --release --config tools/release-fat.toml --target-dir target/fat-smoke`
and run the resulting binary with `--mock --smoke`. The [experimental
profile](../tools/release-fat.toml) uses fat LTO and aborts on panic.
See [PROGRESS.md](PROGRESS.md) for the run and [DECISIONS.md](decisions/DECISIONS.md#release-startup-experiment)
for the trade-off.

## Launch performance (2026-12-16)

Owner report: opening the client feels slower than the original Telegram
Desktop. Measured on the release build (process start → visible client
window, `--mock`): 986 ms on the first launch of a fresh copy, 416–431 ms
warm, so the window is not the slow part; the real-mode wait after it is
not instrumented yet. The owned sequence (order and status in
[BACKLOG.md](BACKLOG.md) §«Launch performance»): a repeatable launch
harness, opt-in phase marks through `tg_core::perf`, a shipped `strip` +
fat-LTO profile with unwinding kept, a bounded dialog cache for an instant
list, and a lazy `tdjson` start only if the marks show the DLL load
dominating.

## Phase B — broader media

- Animated sticker playback (.tgs decoder) and in-app playback surfaces
  remain Phase B. Already landed: voice/video/audio/document tiles with
  durations opening the system player via the extension allowlist, GIF
  first-frame inline, lightbox zoom, multi-forward, chat mute (2026-12-11).
  Partial text selection is v0.1 finish item 5 above, not Phase B.

## Phase C — platform and accounts

- Linux support requires the [graphics settings and recovery path](#graphics-api-selection).
- Multi-account, secret chats, calls, i18n, WASM plugins, expanded Vim mode
  and theme editor. (Light theme landed 2026-12-13 via the design port
  track — day-blue in Settings, dark default unchanged; it is no longer
  a Phase C item.)
- Owner direction recorded in [DECISIONS.md](decisions/DECISIONS.md):
  plugins are deferred; a TUI frontend comes only after the `tg-app` seam
  is proven by the GUI; customization comes after tdesktop parity.

## Beyond the horizon

- Porting `tg-ws-proxy` inside the client: a separate networking project with
  its own WebSocket/obfuscated2 tests; the bridge stays unchanged in phase A.
- Full Tantivy-style local indexing is intentionally not planned. Current
  search (TDLib default): `search_messages` (global) and
  `search_chat_messages` (in-chat) via the adapter, relevance-bound by
  query/selection epochs over the bounded loaded cache. The grammers-era
  `messages.search` wording is legacy (frozen path only).
