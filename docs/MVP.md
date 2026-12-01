# tg-rs MVP

## Product goal

Ship a usable Windows desktop Telegram client for one account: sign in, find a
conversation, read and send messages, reply with clear context, view shared
photos, and recover visibly from connection failures.

The MVP is a stability and acceptance milestone for the existing Phase A
client, not a feature-count milestone. Do not add new subsystems until the
release gates below pass.

## Included in the MVP

- Windows x64, one Telegram account, dark theme, keyboard-first navigation.
- Existing-session startup and GUI phone/code/2FA login.
- Conversation list and history for private chats, groups and channels;
  correct sender identity, outgoing/incoming alignment and unread state.
- Text send, acknowledgement/failure state, retry, and replies that show the
  original sender and a compact excerpt.
- Photo and static-sticker previews; open a photo in the bounded full-window
  viewer. Lazy avatars for visible chats and group authors.
- Basic conversation search, drafts, and existing core actions needed to
  operate a chat (edit, delete, copy, mark read and archive).
- Existing SOCKS5-to-MTProto proxy path and a visible retry/offline state.
- Bounded history, image decoding and media cache; no secrets in logs.

## Explicitly out of scope

- Multiple accounts, secret chats, calls, voice/video playback, animated
  stickers, plugins, WASM, i18n, light theme and theme editor.
- Replacing the transport/proxy architecture, full local indexing, or broad
  refactors without a reproduced defect or profile evidence.

## Release gates

### 1. Build and automated checks

- A clean Windows checkout completes `cargo build --release`.
- `cargo fmt --all -- --check`, strict Clippy, `cargo test --all`, rustdoc and
  staged/full-history gitleaks scans pass.
- `cargo run -- --mock` opens and closes without panic; automated checks never
  read real session files or contact Telegram.

### 2. Owner's live acceptance

Run the relevant steps in [MANUAL_TESTS.md](../MANUAL_TESTS.md) with a test
account and working proxy. At minimum, record PASS/FAIL and build hash for:

- Startup, reconnect and expired-session login: items 1, 41–43.
- Incoming/outgoing messages, group/channel identities and reply context:
  items 47–48, 57–58 and 64.
- Photo open/close, static sticker, visible avatars and older history:
  items 26, 27 and 63.
- Scroll, unread state and recovery after a live update: items 2, 4, 21 and 56.

Mutating checks are run by the owner only. Any failed gate becomes a blocker
with a reproducible case; do not mark the MVP ready based on offline tests.

### 3. Usability and resource budgets

- No clipped avatars, wrapped sender labels, broken left/right message
  alignment, or blank reply previews in the accepted screenshots.
- No lost sent messages or drafts during a normal reconnect/restart; failures
  remain visible and retryable.
- Respect the current 500-message history, 1,000-dialog and 200 MiB media-cache
  limits. Measure the real renderer on the owner's machine; the headless
  `--mem-report` is useful regression evidence, not proof of GPU frame time.
- No reproducible crash, unbounded retry loop, or high-severity data-loss issue.

### 4. Release handoff

- Record all live results and known limitations in [MANUAL_TESTS.md](../MANUAL_TESTS.md)
  and [FINAL_REPORT.md](../FINAL_REPORT.md).
- Provide a release build and clear first-run/proxy setup instructions.
- Keep secrets, real session data and personal test-account content out of the
  repository and screenshots.

## Current status (2026-12-01)

The core feature slice is implemented and the latest recorded workspace run
passed 189 tests, strict Clippy, formatting and rustdoc. A mock workload with
10,000 messages and 1,000 dialogs measured 12.61 MiB loaded working set and
24 ms total headless scroll simulation.

**MVP is not yet accepted.** Live workflows, visual fidelity, native renderer
timings and release packaging still need owner verification. The newest photo
viewer and reply preview changes are specifically Manual-pending in items 26
and 64. Investigate reported proxy `-404` transport failures before release if
they reproduce with the owner's known-good proxy; warnings from a malformed
local hosts file should be triaged separately from application behavior.

## Suggested order

1. Finish the current manual test pass and collect failures with screenshots,
   logs and build hash.
2. Fix only reproduced MVP blockers; keep feature work out of this pass.
3. Re-run the automated gates and the affected live checks.
4. Build and verify the release binary, complete the handoff documents, then
   call Phase A MVP accepted.
