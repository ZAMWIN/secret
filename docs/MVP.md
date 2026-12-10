# Release gates

This file is the single source of truth for what counts as ready. It defines
named releases and the gates each release must pass. Scope and slice history
live in [ROADMAP.md](ROADMAP.md); ideas live in [IDEAS.md](IDEAS.md); evidence
and live results are recorded in [PROGRESS.md](PROGRESS.md). A live check is
never considered done until a `Manual-pending` line in `PROGRESS.md` says what
the owner still has to verify.

## Releases

### v0.1 — daily driver

The client a person can use every day. Item lists are taken from
[ROADMAP.md](ROADMAP.md) and [IDEAS.md](IDEAS.md); no new items are introduced
here.

- Windows x64, one account, dark theme, keyboard-first navigation; existing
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
- SOCKS5-to-MTProto proxy path with a visible retry/offline state, bounded
  history, image decoding and media cache, no secrets in logs.

### v0.2 — media

These are the Phase B items of [ROADMAP.md](ROADMAP.md). They are heavy for the
memory budget, so each stays lazy or optional: it must not load or allocate
until the user opens the corresponding message.

- Animated stickers and their own bounded cache.
- Voice notes and their player surface.
- Video messages with their own cache and player surface.
- Lightbox zoom, multi-forward, mute and partial text selection (stretch items
  promoted in Phase B).

### v0.3 and later

Phase C and the post-MVP backlog: multi-account, secret chats, calls, i18n,
WASM plugins, expanded Vim mode, theme editor and light theme; compact chat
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
  rows per chat, 1,000 loaded dialogs, 200 MiB media cache.
- **RSS with one chat open must stay at or below the agreed limit.** Measure it
  live on the owner's machine; the headless `--mem-report` is regression
  evidence, not proof of renderer frame time or live RSS. A feature that
  exceeds the limit is made lazy or optional instead of being dropped from the
  release without a decision.
- No reproducible crash, unbounded retry loop or high-severity data-loss issue.

### 4. Handoff

- Record all live results and known limitations in [PROGRESS.md](PROGRESS.md)
  and [FINAL_REPORT.md](FINAL_REPORT.md).
- Provide a release build and clear first-run/proxy setup instructions.
- Keep secrets, real session data and personal test-account content out of the
  repository and screenshots.

OWNER DECISION: confirm the release split (v0.1 daily driver, v0.2 media,
v0.3 and later) and set the memory budget in RSS MB with one chat open.
