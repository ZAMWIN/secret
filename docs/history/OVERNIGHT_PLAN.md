# Overnight plan — доводка tg-rs до ежедневного клиента (2026-12-10)

Owner directive: work autonomously, live verification only by the owner
in the morning. Rules: one slice at a time (single owner per file at a
time), regression test -> fmt/clippy/test -> one commit -> PROGRESS line.
Stop condition: >5 iterations on one problem -> record as Manual-pending
in PROGRESS and move on. No live account in automated checks (only
`--mock` / fixtures). Commits local on `main`, one plain subject line.

Status key: [ ] todo, [x] done, [~] in progress.

> **Superseded (2026-12-12 docs-polish-2):** this plan is historical.
> Its completed slices are recorded in [PROGRESS.md](../PROGRESS.md); open
> work now lives in the owner-approved v0.1 finish list (FINISH-1) in
> [ROADMAP.md](../ROADMAP.md) / [BACKLOG.md](../BACKLOG.md). Do not execute from
> this file; statuses below are as-of their completion commits.

## Phase 0 — transport (done: fe24002, 14b6fdf)

- [x] updateMessageSendSucceeded/Failed mapping with local->random ack
      registry; no eternally-Sending rows; 406 still silent.
- [x] updateChatPosition/updateChatLastMessage -> ChatUpsert; dialog
      order = server ChatPosition.order (desc, id tiebreak), archive is
      its own list and is never merged into main order.
- [x] openChat/closeChat pairing on history loads.
- [x] Sender-name cache in LiveBridge; broadcast lag now logged.
- [x] MessageAnimatedEmoji renders its glyph instead of "[Emoji]".

## Phase 1 — correctness slices

- [x] Reply quotes: use MessageReplyToMessage.quote first, then content,
      then get_message fallback (bounded, cached) in history and live
      paths, so bubbles quote the real sender+text (owner screenshot
      "Original message" placeholder). Done in 053315d.
- [x] History completeness: LoadNewer symmetric paging (Delta append +
      trim keeping the anchor end), older-request latch reset on page
      failure, first-open completeness (openChat already landed).
      Done in 3879594 (+ clippy follow-up in the media commit).
- [x] Photo pipeline: preview variant chosen by display size (smallest
      variant covering 720px instead of the smallest overall, photo slot
      widened 360->480). Bubble-overflow geometry from the screenshot
      was the composite crop plus the narrow slot; re-check on the
      morning screenshot. Larger size on open is the lightbox path.
- [x] Live latency: bridge must not block on per-update RPCs (sender
      cache landed; check remaining sequential awaits), lag recovery =
      re-fetch affected chat history on lagged stream instead of
      pts-style math. Done in 6bd2a50.

## Phase 2 — design parity with the original client

- [x] Bubble footer inline: time+ticks on the last text line when they
      fit (tdesktop layout), own line otherwise. Done in 94beaaa
      (plain text only; rich-text/reaction bubbles keep the own line).
- [x] Channel post signature under the bubble (author avatar+name),
      views/date footer already landed. Done in e613c9b.
- [ ] Sidebar/header/composer metrics against tdesktop screenshots
      supplied by the owner; token tweaks only with a screenshot pair.
- [x] Big emoji rendering for single-emoji messages (animated emoji
      sticker is animation; glyph at display size is the v1).
      Done in 94beaaa; live view counters in b4e2b7c, search epochs
      (A05) in 1a7f676.

## Phase 3 — gates before grammers retirement (ADR 0010)

- [ ] Owner live smoke: login (all routes), folders/order/pinned,
      history both directions without reopening, reply quotes, emoji
      send/receive, photo open quality, live message latency,
      logout->relogin.
- [ ] RSS/startup measured in real mode; owner sets the budget.
- [ ] Then: one release with grammers escape hatch, removal slice,
      PORTING.md update, tag archive. SQL session file untouched.

## Out of scope tonight

- Animated sticker playback (.tgs) and in-app voice/video playback,
  calls, secret chats (Phase B/C in BACKLOG.roadmap). Voice notes,
  video notes, audio and documents now render as labeled tiles that
  open the downloaded file in the system player (4354f0e); sticker
  sending landed in e1c2988.
- RX-4 available-reactions precheck (needs live error codes first).
- Vendored tdlib-rs patch for schema drift (isolation via td_core::call
  is the interim; revisit if panics appear in uncovered call paths).
