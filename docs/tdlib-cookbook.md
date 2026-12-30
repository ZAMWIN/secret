# TDLib cookbook — the calls this client actually uses

**Vendor state:** current library configuration, version metadata and
patches are in [TDLIB_RS_VENDOR.md](TDLIB_RS_VENDOR.md) (single source;
older TDLIB_RS_REVIEW is historical). This cookbook is the table of
calls; the exact client-used API surface is
[lib/COMPATIBILITY.md](lib/COMPATIBILITY.md).

Pinned stack: `tdlib-rs 1.4` (features `download-tdlib` in `td-core`),
tdjson 1.8.61. The generated Rust types are the API reference: after a
build they live in `target/debug/build/tdlib-rs-*/out/generated.rs`
(enums/types/functions). Check a name there before calling it; a name
that does not compile does not exist.

**Pinned-version rule:** verify every name against the generated types of
the *vendored* `tdlib-rs` and `reference/td` **at the pinned tdjson
1.8.61** — upstream `main` may differ (the `gift.background` schema-drift
lesson: tdjson 1.8.61 omits a field the older schema required; the patch
is in [vendor/README.md](../vendor/README.md)). Never copy a call shape
from current upstream docs without checking it compiles against the pin.
This table lists only calls actually present in the adapter (read-only
extraction, 2026-12-12); extending it is part of the change that adds a
call.

## Rules

- Typed `tdlib_rs::functions::*` only. **Never** raw JSON strings or a
  hand-rolled `td_send` bypass — the compiler rejecting an invented
  method is the point.
- Every function takes the TDLib `client_id` as its last argument
  (`client.id()` from `td-core`). Request results map through
  `td_error` into `td_core::TdError { code, message }` so callers can
  classify typed codes (406 = silent, 420 = flood wait).
- Authorization state arrives as `updateAuthorizationState` updates,
  never as an awaited response. Auth submits run in the background and
  `TdSession::next_step` races their answer against the next update
  (see `crates/td-core/src/session.rs`). Never await
  `get_authorization_state`.
- `set_log_verbosity_level(1)` runs before any request that could carry
  credentials or message text. Never raise it in production code paths.
- A new call goes in this table in the same change, with a fixture or
  unit test where the mapping is pure.
- Message/chat-bearing calls go through `td_core::call` (panic
  containment). `call` is time-bounded (30 s) and is for **reads**
  only: a timed-out read changed nothing and is safe to retry.
  **Mutating** calls (send/forward/edit/delete/pin/react/archive/
  proxy/folder/mute/block/storage) go through `td_core::call_mutating`
  — same containment, no clock: a mutation that reached the server
  but timed out locally would look like a failure and invite a
  duplicate retry; confirmation comes from tdjson events.

## Session and transport (`td-core`)

| Call | Purpose in this client |
| --- | --- |
| `set_log_verbosity_level` | Errors-only TDLib logging (1), set before the first state request. |
| `get_authorization_state` | Kicks the update stream; response deliberately discarded. |
| `set_tdlib_parameters` | Applies DB/files dirs + api_id/api_hash + `use_test_dc` (`TdClient::configure`; test-DC opt-in via `TG_TD_USE_TEST_DC=1` in tg-app startup, paired with the separate `tdlib-test` directory — see MANUAL_TESTS). |
| `add_proxy` | Registers proxy before first connection: SOCKS5 (`ProxyTypeSocks5`, local bridge) or MTProto (`ProxyTypeMtproto`, native, hex secret). After parameters, the shared sign-in and Settings editor can add and enable a proxy via `td_core::call_mutating` before authorization. |
| `get_proxies` / `enable_proxy` / `remove_proxy` | Address rows by registered id. `map_proxy` drops credentials. Use `disable_proxy` for direct mode. |
| `ping_proxy` | Resolve the id to the registered object inside the adapter. Pass `Some(proxy)` because `None` checks a direct route. Convert `Seconds` to a duration. Refresh replaces all pending checks. |
| `edit_proxy` | Reuse the id and selection flag. For address-only changes reuse the original typed credentials inside the adapter. Reject exact duplicates to prevent TDLib merging rows. HTTP uses `ProxyTypeHttp` with `http_only` false. |
| `set_option` | Set `prefer_ipv6` with `Some(OptionValue::Boolean(...))` after parameters and on changes. Restore a custom route with `enable_proxy` or resolve the Windows manual proxy and register it with `add_proxy`. |
| `disable_proxy` | Direct route: clears any proxy left on the shared client by a previous session, so Direct does not silently stay proxied. |
| `get_option` | Reads `version` for the pinned-version gate (runtime tdjson version vs pinned 1.8.61; mismatch hard-fails unless `TG_RS_ALLOW_TD_VERSION_MISMATCH=1`). |
| `set_authentication_phone_number` | Submit phone; answer raced in `next_step`, state arrives as update. |
| `check_authentication_code` | Submit login code; same race. |
| `check_authentication_password` | Submit 2FA password; same race. |
| `log_out` | Sign out; session then waits for `Closed`/reset of the shared client. |

## Chats, history, folders (`tg-app/src/td_real.rs`)

| Call | Purpose |
| --- | --- |
| `load_chats` | Prime a chat list (main/archive/each custom folder); its "not all loaded" error is ignored by design. |
| `get_chats` | Chat ids of a list after loading. `chats()` pulls Main, Archive **and every announced custom folder list** (`ChatList::Folder`) and dedupes — folder-only chats (pin rides the folder `ChatPosition`) otherwise never enter the sidebar. |
| `get_chat` | Chat snapshot (title, type, photo, unread); also sender-name resolution in `td_live`. |
| `get_user` / `get_user_full_info` | User row + profile bio for private chats. |
| `get_chat_folder` | One custom folder's title/rules. |
| `create_chat_folder` / `edit_chat_folder` / `delete_chat_folder` / `reorder_chat_folders` | Folders manager (Settings → Chat Folders, rail Edit): create/edit return `ChatFolderInfo` then refetch the definition; delete passes empty leave-list (chats stay in All); reorder uses main-list position 0 (non-Premium). Built via pure `folder_spec_to_td`. |
| `get_me` | Account identity and profile at bootstrap → `Delta::Me`. Match `user.id` only against a positive `chatTypePrivate.user_id` for Saved Messages. A `chatTypeSecret` also has a user ID and must stay separate. Frozen grammers returns `None` and classifies its own dialogs. |
| `get_chat_history` | One history page (from-message + limit). |
| `search_messages` | Global message search. |
| `search_chat_messages` | In-chat message search. |
| `get_message` | Single message fetch (forward source, live edit re-read, media planning). |
| `get_message_properties` | Context menu permissions, including independent local delete and revoke flags. Responses are scoped to the popup request. |
| `get_message_link` | Copy one message link via `td_core::call`. The 1.8.61 binding takes zero media timestamp and false album/thread flags. Newer reference schemas add checklist and poll arguments. |

`content_text` exhaustively matches the generated client `MessageContent`.
The pinned schema also declares two bot-only received-data variants (Web App
and Passport). Both are absent from the generated client. `attachment` keeps
captions and file metadata consistent across views. A missing `link_preview`
leaves the original message text available.

## Message actions (`tg-app/src/td_real.rs`)

| Call | Purpose |
| --- | --- |
| `send_message` | Text (with `FormattedText` entities from app markup) and file uploads (`InputMessageContent`). |
| `edit_message_text` | Edit own message text. |
| `delete_messages` | Delete with revoke flag. |
| `view_messages` | Mark read (force_read). |
| `send_chat_action` | Typing action. |
| `forward_messages` | Forward copies to another chat. |
| `add_message_reaction` / `remove_message_reaction` | Reaction toggle (emoji/custom type from the app model). |
| `get_message_available_reactions` | RX-4 picker precheck via `td_core::call`: top/recent/popular lists mapped to emoji glyphs (premium-needed and non-emoji kinds skipped, deduped). |
| `toggle_chat_is_pinned` | Pin/unpin in the chat list. |
| `get_chat_pinned_message` | Current pinned message of a chat, fetched on select and after pin/unpin (400 = no pin → `None`); worker applies `Delta::PinnedMessage`. |
| `pin_chat_message` / `unpin_chat_message` | Pin/unpin a message inside its chat (message-menu actions); no live update exists in the pinned schema, so the adapter refetches after its own change. |
| `set_message_sender_block_list` | Block/unblock from the profile dock (`BlockList::Main` to block, `None` to unblock); sender derived from the chat type (user or chat). `Chat.block_list` in `get_chat` feeds `Profile.blocked`. |
| `delete_chat_history` | Clear history from the header menu (confirm modal first; revoke=true). |
| `delete_chat` | Delete a chat from the header menu (confirm modal first); worker removes the row and selects the next chat. |
| `add_chat_to_list` | Archive/unarchive (`ChatList::Archive` / main). |
| `set_poll_answer` | Submit one or more validated zero-based poll option ids; worker waits for the edited message update. |
| `mark_checklist_tasks_as_done` | Complete or reopen one checklist task by its server task id; the two request vectors are mutually exclusive. |

`MessageDetail` carries structured rendering data without changing the compact
`Message::text` used by previews and search. The UI renders link cards, poll
and quiz options, checklist rows, and service events from that detail.
Use `pollOption.voter_count` and `vote_percentage` only for closed or voted
polls. `messagePinMessage.message_id` can be zero or refer to a deleted row.
Look up excerpts and reply rasters by chat and message. A cross-chat quote
keeps its payload with a zero local jump target.
Poll selections are local UI state until `Vote`; server-confirmed content is
then applied through the normal edited-message path.

## Files and cache

| Call | Purpose |
| --- | --- |
| `download_file` | Feed preview, explicit attachment, full photo, avatar. Register the pending download in the live bridge *before* requesting, so a fast completion update is not lost; priority 1, synchronous flag off here. The worker `auto_download_media` gate applies to automatic previews. The open profile uses a separate cancellable task: `get_chat` → `photo.big`, cached or priority 1 synchronous via `td_core::call`, decoded to at most 224 px. |
| `get_storage_statistics_fast` | `td_core::call` returns `StorageStatisticsFast`. Use only nonnegative `files_size` (bytes). The estimate excludes unknown file types. Keep database, language pack and log sizes separate. Compare with the latest preference when the result arrives. |
| `optimize_storage` | Manual `clear_cache` requests `size=1`. Periodic `TgClient::optimize_storage` passes `storage_plan` with the selected size in bytes and both `ttl_seconds` and `immunity_delay` in seconds. See [cache policy](STORAGE.md) for TDLib 1.8.61 sources and exemptions. |

One `updateFile` can satisfy several messages. Register each distinct
`(chat_id, message_id)` before `download_file`. A completed response and an
`updateFile` both consume the same pending batch. Re-registering the target
on the response would duplicate a preview if the update arrived first.
Cached stickers and photos bypass `download_file` through `LiveBridge::expect`.
`preview_file` accepts only these two types. Recheck after `get_message`:
an edited message can now be a document. Only `request_attachment` may
download `attachment_file`; `full_file` is reserved for photos. See the
[download policy](STORAGE.md#downloads).
For inline photos prefer a completed local size. For remote sizes reserve the
largest for the viewer if another size reaches 320 px. Aim for 720 px among
the remaining sizes. With auto-download off, decode cached rows locally;
only an explicit load or retry can start a remote preview. Failed lookups,
starts and stopped transfers release the loading indicator. Missing events
become retryable on the first maintenance tick after 30 seconds for inline
photos or 30 minutes for explicitly requested attachments.

On a failed `download_file` start, remove only the matching target. Keep
processing the remaining preview or avatar requests. The preview budget
is 32 message IDs per batch, including failures. Return the first reportable
error after the batch; if all errors are 406, preserve the typed error so
the worker can suppress it.

### Sticker previews

The picker maps each original remote ID to the file IDs for its WebP/JPEG
thumbnail and, for static WebP, its original. The offline `get_file` call
refreshes each local path when the tile is requested. Try all cached copies
first. If enabled or explicitly requested, try `download_file` with
`synchronous=true`, thumbnail first. Decode at 96 px. The grid queues up to
30 entries from the first visible row. Four tasks run at most, each with a
12-second timeout. Leaving the tab drops pending work. A new window request
can retry missing tiles. Sending always uses the original remote ID.

In the feed, `stickerFormatWebp` prefers `sticker.sticker` and can fall back
to an available still thumbnail. For `stickerFormatTgs` and
`stickerFormatWebm`, use only `sticker.thumbnail.file` (WebP or JPEG in
1.8.61). With auto-download on, the bridge decodes a completed local file;
otherwise the same selection drives `download_file`. With auto-download off,
the worker decodes only completed paths from the message snapshot, without
`get_message` or `download_file` for previews.
Keep `sticker.emoji` separate from the caption. The picker still sends the
original sticker's remote ID, even when the preview is missing.

## Update translation (`tg-app/src/td_live.rs`)

`Update` variants are matched in `LiveBridge::handle` and projected to
app `LiveEvent`s: new/edited messages (re-read via `get_message`),
deletions, read receipts, reactions, typing (chat title via
`get_chat`), presence, connection state (disconnect only), and file
download completion via the pending-download map. Entity offsets in
`FormattedText` are UTF-16 code units — `td_markup` converts both ways.

For pending `send_message` results, `TdTg::accepted` keeps the negative UI
id. History may already contain the positive temporary `message.id`.
`LiveBridge::register_ack` publishes that alias with the chat and send token
before releasing any early ACK. Match `updateMessageSendSucceeded` and
`updateMessageSendFailed` by chat and `old_message_id`. The pending state's
`sending_id` may be zero. Map the entire success message: its content can
change and a separate server echo may never arrive. A non-cache
`updateDeleteMessages` for the temporary id can replace a failure update;
retire the placeholder and the pending registration in that case.
See [outgoing message identity](decisions/DECISIONS.md#outgoing-message-identity-2026-12-29).

For a confirmed clipboard photo, use `send_message` with the **1.8.61**
`InputMessagePhoto` fields: `InputFile::Local` in `photo`, width and height
on the same object. Send a nonblank caption through `outgoing_text` in the
same photo message, with UTF-16 entity offsets. Leave `caption` absent for
an empty field. The newer nested `inputPhoto` shape in the
reference checkout is incompatible with this pin. Limit the PNG to 10 MB,
the sum of dimensions to 10,000 px and the aspect ratio to 20:1. Keep the
source available through a pending result until success, failure or removal.
See [clipboard lifetime](decisions/DECISIONS.md#clipboard-photos-2026-12-29).

Folder announcements arrive only as `updateChatFolders` pushes (there
is no `getChatFolders` pull function in the pinned 1.8.61 schema).
`LiveBridge::spawn` therefore subscribes to the td-core broadcast
**synchronously before** spawning its forwarding task — the broadcast
has no replay, and a subscribe deferred into the task could miss the
post-authorization burst on fast session restore, leaving the rail
with All/Archived only until the next folder change. `folder_infos`
waits up to 5 s for the first announcement at bootstrap;
`folder_infos_snapshot` is the instant, no-wait variant.
`updateChatFolders` also republishes the full folder list live via
`fetch_folders` + `LiveEvent::Folders`.

## Upstream status (checked 2026-12-13)

crates.io `tdlib-rs` latest stable is **1.4.0 — the version vendored
here** (registry checksum matches `vendor/README.md`). There is no
newer crate release to update to, and tdlib-rs publishes no newer
tdjson assets than 1.8.61. A tdjson upgrade means self-building
newer TDLib (option C in [TDLIB_RS_REVIEW.md](history/TDLIB_RS_REVIEW.md)) —
an owner decision, not a routine bump. The vendored copy carries the
local patches listed in [vendor/README.md](../vendor/README.md)
(SHA-256-pinned tdjson zip, unwrap-free generated getters, TL fix);
keep them on any rebase.

## In the pin but not yet used (candidates, verified 2026-12-13)

Present in the pinned 1.8.61 schema/generated types, currently
unused — candidates for the modal-window slices in
[DESIGN.md](DESIGN.md). Line refs are into
`vendor/tdlib-rs/tl/api.tl`; verify the generated name compiles
before use (the pinned-version rule above).

| Call (snake_case) | TL line | Planned use |
| --- | --- | --- |
| ~~`create_chat_folder` / `edit_chat_folder` / `delete_chat_folder` / `reorder_chat_folders`~~ | 12054 / 12057 / 12060 / 12069 | **Used** since port 3 (folders manager) |
| `get_chat_folder_chat_count` | 12066 | Folder row counts in the rail/manager |
| `get_chat_pinned_message` | generated fns | Pinned-message bar under the chat header |
| `pin_chat_message` / `unpin_chat_message` | 12248 / 12251 | Pin actions in the message menu |
| ~~`delete_chat_history`~~ | 10822 | **Used** since port 2.6 (confirm modal in shell) |
| ~~`delete_chat`~~ | 10827 | **Used** since port 2.6 (confirm modal in shell) |
| ~~`get_proxies` / `edit_proxy` / `remove_proxy`~~ | 14848 / 14836 / 14845 | **Used** since port 2.4 (Settings proxy page) |
| `set_option` | 14307 | Future option-driven settings (`get_option` already used for the version gate) |
| `get_message_thread` / `get_message_thread_history` | 10565 / 10816 | Thread view (Phase C) |
| `get_installed_backgrounds` | 14201 | Wallpaper picker (only if a light/custom background ever lands) |
