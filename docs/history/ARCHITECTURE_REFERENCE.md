# Architecture reference — upstream td + tdesktop vs tg-rs

Local clones (gitignored, present on the owner's machine):
`reference/td` (TDLib core, github.com/tdlib/td) and
`reference/tdesktop` (the official desktop client). This note maps
their layers to ours so future work copies proven patterns instead of
re-inventing them. It is a map, not a porting ledger; actual ports cite
upstream path+function in source and PORTING.md.

## The two upstream architectures

### td — TDLib core (`reference/td`)

Actor-based C++ library. Layers bottom-up:

- `tdactor` — actor runtime.
- `tdnet` — network (sockets, proxies incl. MTProto proxy support).
- `tddb` — SQLite persistence.
- `tdmtproto` — MTProto transport/crypto.
- `td/telegram` — the client logic managers: `DialogManager` (chat
  lists, positions/orders, folders), `MessagesManager` (history paging,
  send lifecycle incl. `updateMessageSendSucceeded/Failed` generation,
  read receipts, `openChat` tracking), `FilesManager` (downloads with
  progress), `AuthManager` (authorization state machine).
- `tdjson` — C ABI JSON interface (`td_send`/`td_receive`/`td_execute`).

Example clients (`example/python/tdjson_example.py`,
`example/cpp/td_simple_client.cpp`) show the canonical consumption
pattern: loop on `updateAuthorizationState`, parameters -> phone ->
code -> password -> ready, then a plain update loop. Our
`td-core::TdSession` mirrors that state machine.

### tdesktop — the GUI client (`reference/tdesktop/Telegram/SourceFiles`)

- `api/` — RPC wrappers over its MTProto session (`api_chat_filters`,
  `api_invite`, …), one file pair per feature area.
- `data/` — domain model (`Data::Chat`, `Data::Message`, …): the
  single source of truth the UI renders.
- `dialogs/` — dialog list model and sorting driven by server order.
- `history/` + `history/view/` — message model and view elements
  (bubbles, media, replies, reactions, footers).
- `window/`, `main/` — shell, controllers, themes.
- `ui/` — widget toolkit; `layout/` — rich text layout engine.
- `media/`, `storage/`, `ffmpeg/`, `calls/` — viewers, cache, media
  pipeline, calls.

## Mapping to tg-rs

| Upstream | tg-rs |
| --- | --- |
| tdjson C API + `td_api.tl` | `td-core` + vendored `tdlib-rs` (`vendor/tdlib-rs`) |
| td example auth loop | `td_core::TdSession` |
| `DialogManager` positions/folders | `map_chat` orders + `State` sort (server order wins) |
| `MessagesManager` send lifecycle | `TdTg::send` + ack registry + `updateMessageSendSucceeded/Failed` in `td_live` |
| `FilesManager` downloads | `LiveBridge` pending downloads (`td_live`) |
| tdesktop `api/*` feature wrappers | `TdTg` (td_real) TgClient methods |
| tdesktop `data/*` model | `tg-app::model` + single-writer `State` |
| tdesktop `dialogs/` list | `State` chats (server order) + `tg-ui::sidebar` |
| tdesktop `history/view` | `tg-ui::feed` bubbles/footers |
| tdesktop `layout/` text | `layout-core` + `tg_app::text` |
| (no upstream analogue) | `MockTg` offline test double |

## Known gaps in tdlib-rs vs td core (2026-12-10)

- Generated types can lag the tdjson binary: `Gift.background` was
  required by the crate's TL but omitted by tdjson 1.8.61 — patched by
  vendoring (see `vendor/README.md`, ADR in PROGRESS 2026-12-11).
  Generated getters still `unwrap()` on any future drift; our
  `td_core::call` spawn isolation is the mitigation, not the cure.
- No `td_execute` synchronous-query API is exposed (local queries such
  as `getTextEntities` are unavailable; we convert markup ourselves).
- There is no `updateMessageViews` in this schema; live channel view
  counts ride in `updateMessageInteractionInfo.view_count` and are
  translated by the bridge (`LiveEvent::MessageViews`, 2026-12-11).
- Available-reactions RPC (`getMessageAvailableReactions`,
  RX-4) exists in the schema but is unused; progressive JPEG prefixes
  (`PhotoSize.progressive_sizes`) are unused.
- Content kinds we still placeholder as text: location, contact,
  call, dice, game, story, invoice, poll details in history
  (see `content_text` in td_real); voice notes, video notes, audio,
  video and documents render as labeled tiles opening the downloaded
  file externally. Animated sticker playback (.tgs) is out of scope
  until a decoder exists; the sticker picker shows emoji glyphs and
  sends by remote file id.

## Rule of thumb for new work

New protocol behavior: check `td_api.tl` (vendored copy) and the
tdesktop equivalent feature file first, then implement in the mapped
layer above — never invent ordering, paging or lifecycle semantics
locally when TDLib already defines them.
