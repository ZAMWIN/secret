# Roadmap

Follow the ordered slices below. [FEATURES.md](FEATURES.md) records current
verification; [PROGRESS.md](../PROGRESS.md) records commits and gate results.

| Stage | Slice | Exit criterion |
| --- | --- | --- |
| S0 | Audit and foundation | GPLv3, MSRV, evidence-backed docs, migration ADRs |
| S1 | App core v2 | Single Store writer, async adapter, MockTg, ordered actions/events and send transitions |
| S2 | Slint shell | Tokenized themes, SVG rail, dialogs/header and empty/loading UI, local dates |
| S3 | History | Stable wrap and bubble geometry, grouping, timestamps, anchored paging, unread/jump |
| S4 | Composer | Keyboard, optimistic send, edit/reply, drafts, typing and emoji |
| S5 | Menus | Copy, forward, message/dialog actions and destructive confirmations |
| S6 | Organization | Server filters and per-folder pins, archive, cursor, unread title and taskbar overlay |
| S7 | Search | Debounced local/server chat search and global peer/message results, paging and jump |
| S8 | Photos | Preview/full dedup and disk LRU, lightbox, captions and upload progress |
| S9 | Stickers and emoji | Still WebP stickers and color emoji rendering |
| S10 | Profiles and settings | Peer profile, four settings pages, JSON persistence, clear cache, mocked logout |
| S11 | Performance | Bounded caches, 10k/1k stress fixture, RSS and startup measurements |
| S12 | Delivery | Remove legacy and v2 gate after parity; final scan, reports and manual checklist |

## Stretch, after Must features

Multi-forward, mute, lightbox zoom, sticker sending, extended selection.
Preserve the existing j/k mapping without expanding Vim behavior.

## Beyond the horizon

- Video, voice messages, calls and animated stickers: separate media, animation
  or real-time systems.
- Secret chats and multi-account: separate security and persistence work.
- i18n, WASM plugins and expanded Vim mode: separate integration surfaces.
- Theme editor: tokens are in scope; editor and theme distribution are deferred.
