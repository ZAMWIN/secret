# Release gates


This file is the single source of truth for what counts as ready. It defines
named releases and the gates each release must pass. Scope and slice history
live in [ROADMAP.md](ROADMAP.md); ideas live in [IDEAS.md](IDEAS.md); evidence
and live results are recorded in [PROGRESS.md](PROGRESS.md). A live check is
never considered done until a <!-- `Manual-pending` --> line in `PROGRESS.md` says what
the owner still has to verify.

## Releases

### v0.1 — daily driver

The client a person can use every day. Item lists are taken from
[ROADMAP.md](ROADMAP.md) and [IDEAS.md](IDEAS.md); no new items are introduced
here.

- Windows x64, one account, dark theme by default (light day-blue theme
  available in Settings since the 2026-12-13 port track; dark stays the
  default and the memory-gate scenario), keyboard-first navigation; existing
  session startup and GUI phone/code/2FA login.
- Conversation list and history for private chats, groups and channels, with
  correct sender identity, left/right alignment and unread state (S3, S4).
- Text send with acknowledgement, visible failure and retry; replies that show
  the original sender and a compact excerpt (S2, S5).
- Photo and static-sticker previews with the bounded full-window viewer, lazy
  avatars for visible rows and authors (S9).
- In-chat and global search with debounce, merged results and jump/highlight
  (S8). Search remains relevance-bound: a new query cancels the previous one
  and late results are ignored.
- Server folders, archive and per-folder unread counters (S7).
- Emoji reactions, forwarding, drafts, edit/delete/copy, mark read, profiles,
  settings and logout (S5, S6, S10, plus the reaction and forward slices in
  [PROGRESS.md](PROGRESS.md)).
- Three proxy routes (Direct / native MTProto `addProxy` / SOCKS5 bridge)
  behind the login-screen route toggle, with a visible retry/offline state;
  bounded history, image decoding and media storage, no secrets in logs.
  TDLib is the default backend; grammers is the frozen escape hatch
  (ADR 0010).
- Landed in code since (2026-12-12/13, live checks) <!-- Manual-pending -->:
  QR sign-in with logout back-path, test-DC opt-in + guard, pinned
  message bar, folders manager CRUD, proxy manager page, light
  day-blue theme, tray + balloons + start-minimized (ADR 0012),
  RX-4 picker, selection overlay, JumpTo anchoring, About card.

### v0.2 — media

These are the Phase B items of [ROADMAP.md](ROADMAP.md). They are heavy for the
memory budget, so each stays lazy or optional: it must not load or allocate
until the user opens the corresponding message.

- Animated stickers and their own bounded cache.
- Voice notes and their player surface.
- Video messages with their own cache and player surface.
- Lightbox zoom, multi-forward and mute already landed (2026-12-11).
  Read-only text-selection overlay landed as FINISH-1 item 5 (inline
  selectable text remains future work); JumpTo anchoring (item 6) and
  the About/diagnostics card (item 7) likewise landed in code.

### v0.3 and later

Phase C and the post-MVP backlog: multi-account, secret chats, calls, i18n,
WASM plugins, expanded Vim mode and theme editor (light theme itself
landed 2026-12-13 via the design port track, dark default unchanged); compact chat
list, go-to-first-message, copy `@username`, full last-seen time and
last-seen in the chat list, always-on-top, hiding own phone number in the
profile, search selected text, media prefetch margin, local folders, custom
text replacements, forward without author or to several chats, showing
datacenter and original file date, and streamer mode. Items retained from
[IDEAS.md](IDEAS.md) only; see that file for source and cost.

## Gates for every release

### 1. Automated checks

- A clean Windows checkout completes `cargo build --release`.
- `cargo fmt --all -- --check`, strict `cargo clippy --all-targets
  --all-features -- -D warnings`, `cargo test --all`, rustdoc and
  staged/full-history gitleaks scans pass.
- `cargo run -- --mock` opens and closes without a panic. Automated checks
  never read real session files or contact Telegram.

### 2. Owner live checks

The owner runs the client and records PASS/FAIL with the build hash in
[PROGRESS.md](PROGRESS.md). Each release lists the areas it needs checked:

- v0.1: startup, reconnect and expired-session login; incoming/outgoing
  messages, group and channel identities and reply context; photo open/close,
  static sticker, visible avatars and older history; scroll, unread state and
  recovery after a live update; reactions and forwarding against a second
  account.
- v0.2: each new media kind when actually opened, plus the memory measurement
  below with that media loaded.

A failed gate becomes a blocker with a reproducible case. Offline tests alone
never mark a release ready. Mutating checks are run by the owner only.

### 3. Usability and resource budgets

- No clipped avatars, wrapped sender labels, broken left/right alignment or
  blank reply previews in the accepted screenshots.
- No lost sent messages or drafts during a normal reconnect/restart; failures
  stay visible and retryable.
- Bounds recorded in [ARCHITECTURE.md](ARCHITECTURE.md) still hold: 500 history
  rows per chat, 1,000 loaded dialogs. Disk storage follows the persisted
  `storage_limit` policy in [STORAGE.md](STORAGE.md) (default 1 GiB target,
  idle TTL 14 days, immunity 3600 s, periodic `optimizeStorage`): empty
  file-type filters spare thumbnails/profile photos/stickers/wallpapers
  and the immunity window lets `files/` exceed the cap between runs —
  that is policy working as designed, not a gate failure. (The frozen
  grammers cache keeps its own 200 MiB bound; it is not the TDLib gate.)
- **Memory: Private Working Set in the release GUI must stay at or below
  the agreed limit** — canonical metric and scenarios (cold-start /
  one-chat / after-scroll, sampled via WMI `WorkingSetPrivate`) are
  defined in [MEMORY.md](MEMORY.md) §0/§4; every figure names binary,
  renderer, backend, scenario and time. Measure live on the owner's
  machine; the headless `--mem-report` loaded working-set is a different
  metric and is regression evidence only, never proof of GUI memory.
  **Numeric budget (owner-confirmed 2026-12-12): Private Working Set
  ≤200 MB in the after-scroll scenario, release GUI, default renderer.**
  Rationale recorded in DECISIONS.md: reachable under the tiny-skia
  default (66 MB Private idle measured), it was the PROGRESS proposal;
  ADR 0011's “≤150 MB rule” decided the renderer default, not this
  product budget, and the BACKLOG “measured +20%” rubber-stamp stays
  rejected. A feature that exceeds the limit is made lazy or optional
  instead of being dropped without a decision. The after-scroll sample
  itself is still outstanding (owner). <!-- Manual-pending -->
- No reproducible crash, unbounded retry loop or high-severity data-loss issue.

### 4. Handoff

- Record all live results and known limitations in [PROGRESS.md](PROGRESS.md)
  and [FINAL_REPORT.md](history/FINAL_REPORT.md).
- Provide a release build and clear first-run/proxy setup instructions.
- Keep secrets, real session data and personal test-account content out of the
  repository and screenshots.

### v0.1 exit checklist (all required; none is owner-verified yet)

1. FINISH-1 items 0–10 in [ROADMAP.md](ROADMAP.md) complete **in code**
   (incl. ADR 0012 phase 2 tray/balloons, 2026-12-13; per-item status
   lives there and in PROGRESS). Live verification is recorded in the evidence journal. <!-- Manual-pending -->
2. ADR 0010 live-smoke gate (7 numeric criteria in PROGRESS.md), owner-run,
   mutating checks only in Saved Messages («Избранное»).
3. PACK-1 release zip verified from a clean directory (exe + DLLs,
   FIRST_RUN, SHA256SUMS) — **done offline** (`tools/package-release.ps1`,
   clean-dir smoke exit 0; see PROGRESS). Remaining is owner live-smoke,
   the after-scroll sample and the device matrix below.
4. License text settled: **GPL-3.0-or-later** (owner-confirmed 2026-12-12).
5. Distribution uses the recipient's own `api_id`/`api_hash` from
   environment only; no credentials ship in the zip or the repo.
6. Device coverage is sampled ad hoc by the owner during normal use
   (Win10/11, DPI 100/125/150%, tiny-skia default vs wgpu DX12/Vulkan,
   old Intel driver, low RAM); the former matrix is archived in
   [history/MANUAL_TESTS.md](history/MANUAL_TESTS.md). Linux and macOS
   remain outside the Windows v0.1 scope.

Settled by the owner 2026-12-12 (delegated for agent recommendation):
license = GPL-3.0-or-later; memory budget = ≤200 MB Private Working Set
after-scroll (see §3); release split kept as written (v0.1 daily driver,
v0.2 media, v0.3 and later — see DECISIONS.md). No decision from <!-- OWNER DECISION -->
the docs-polish-2 list remains open; new ones are recorded in
DECISIONS.md when they arise.

## Linux graphics

Before shipping a Linux build, verify [graphics API selection](ROADMAP.md#graphics-api-selection):

- Verify a direct mock launch from a clean shell using the documented TDLib
  setup. See the [Arch Linux follow-up](ROADMAP.md#arch-linux-and-hyprland-follow-up).
- Test old preferences, saved API choices across restarts, environment
  overrides and recovery from an unavailable API, including a Windows-only
  setting. Recovery must leave Settings accessible.
- Manual-pending: run the GUI on Linux with tiny-skia, wgpu Auto, Vulkan and
  OpenGL on supported drivers. Confirm the reported API and adapter, scroll
  a media chat and verify fallback when GPU initialization fails.
- Select and verify the [Linux package format](ROADMAP.md#arch-linux-and-hyprland-follow-up)
  before publishing the first Linux build.
