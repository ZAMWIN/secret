# Ideas

## Live product first

Do not treat the MVP as accepted until the recorded gates are verified:

- The MVP is not accepted; live workflows, visual fidelity, native renderer timings, and release packaging still need owner verification ([MVP.md](MVP.md), Current status).
- Owner live acceptance remains required for startup/reconnect/login; incoming/outgoing identities and replies; photo, sticker, avatars and older history; scroll, unread state and live-update recovery ([MVP.md](MVP.md), Owner's live acceptance).
- Investigate reported proxy `-404` transport failures if they reproduce with the owner's known-good proxy; triage malformed local hosts warnings separately ([MVP.md](MVP.md), Current status).
- The latest recorded settings panel, forward banner, edited marker, sender colours, unread switches, config-driven panels, fetched replies, attachment transfer, and TCP_NODELAY A/B checks remain Manual-pending ([../PROGRESS.md](../PROGRESS.md), 2026-12-02 entries).
- `reads::tests::a_lower_target_never_moves_the_cursor_back` remains failing by inspection: `ReadQueue::push` retains the lower pending id while a read is in flight, then `finished` returns it. The test expects `None` ([../crates/tg-app/src/reads.rs](../crates/tg-app/src/reads.rs)); the test was read, not run.

## Post-MVP backlog

All sources below are recorded only at README level; no claim is made about fork implementation.

| Idea | Source | Cost | Note | Status |
|---|---|---:|---|---|
| Compact chat list | tdesktop forks (README level) | small | UI only. | post-MVP |
| Go-to-first-message button | tdesktop forks (README level) | medium | Needs loading the start of history. | post-MVP |
| Copy `@username` | tdesktop forks (README level) | small | — | post-MVP |
| Full last-seen time and last-seen in the chat list | tdesktop forks (README level) | small | — | post-MVP |
| Always-on-top toggle | tdesktop forks (README level) | medium | Windows-specific integration. | post-MVP |
| Hide own phone number in profile/settings | tdesktop forks (README level) | small | — | post-MVP |
| Search selected text | tdesktop forks (README level) | medium | Needs text selection, not present yet. | post-MVP |
| Media prefetch margin while scrolling | tdesktop forks (README level) | medium | Keep memory bounds. | post-MVP |
| Local folders | tdesktop forks (README level) | medium | Own storage, not server folders. | post-MVP |
| Custom text replacements | tdesktop forks (README level) | medium | — | post-MVP |
| Forward without author / to several chats | tdesktop forks (README level) | medium | Today `Worker::handle` forwards text through `Worker::send_to`; verify the API drop-author option before use. | post-MVP |
| Show datacenter and original file date | tdesktop forks (README level) | small | Useful for diagnostics. | post-MVP |
| Streamer mode: hide names/numbers/previews | tdesktop forks (README level) | medium | UI only. | post-MVP |
| Font choice/scale | tdesktop forks (README level) | small | Font scale already exists as persisted `font_percent`; a font-family choice was not found. | post-MVP |

## Do not implement

- Delete-for-everyone checked by default: irreversible default.
- Spoofing the client platform for web apps.
- Fake or local Premium.
- Faking read/online state: ToS-sensitive.
- More accounts and raised upload speed: out of scope.

OWNER DECISION: Do not implement fake read/online state unless the owner explicitly revisits this ToS-sensitive exclusion.
