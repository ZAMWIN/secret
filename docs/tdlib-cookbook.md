# TDLib cookbook — the calls this client actually uses

Pinned stack: `tdlib-rs 1.4` (features `download-tdlib` in `td-core`),
tdjson 1.8.61. The generated Rust types are the API reference: after a
build they live in `target/debug/build/tdlib-rs-*/out/generated.rs`
(enums/types/functions). Check a name there before calling it; a name
that does not compile does not exist.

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

## Session and transport (`td-core`)

| Call | Purpose in this client |
| --- | --- |
| `set_log_verbosity_level` | Errors-only TDLib logging (1), set before the first state request. |
| `get_authorization_state` | Kicks the update stream; response deliberately discarded. |
| `set_tdlib_parameters` | Applies DB/files dirs + api_id/api_hash (`TdClient::configure`). |
| `add_proxy` | Registers proxy before first connection: SOCKS5 (`ProxyTypeSocks5`, local bridge) or MTProto (`ProxyTypeMtproto`, native, hex secret). Only after parameters. |
| `set_authentication_phone_number` | Submit phone; answer raced in `next_step`, state arrives as update. |
| `check_authentication_code` | Submit login code; same race. |
| `check_authentication_password` | Submit 2FA password; same race. |
| `log_out` | Sign out; session then waits for `Closed`/reset of the shared client. |

## Chats, history, folders (`tg-app/src/td_real.rs`)

| Call | Purpose |
| --- | --- |
| `load_chats` | Prime a chat list (main/archive); its "not all loaded" error is ignored by design. |
| `get_chats` | Chat ids of a list after loading. |
| `get_chat` | Chat snapshot (title, type, photo, unread); also sender-name resolution in `td_live`. |
| `get_user` / `get_user_full_info` | User row + profile bio for private chats. |
| `get_chat_folder` | One custom folder's title/rules. |
| `get_chat_history` | One history page (from-message + limit). |
| `search_messages` | Global message search. |
| `search_chat_messages` | In-chat message search. |
| `get_message` | Single message fetch (forward source, live edit re-read, media planning). |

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
| `toggle_chat_is_pinned` | Pin/unpin in the chat list. |
| `add_chat_to_list` | Archive/unarchive (`ChatList::Archive` / main). |

## Files and cache

| Call | Purpose |
| --- | --- |
| `download_file` | Media preview, full photo, avatar. Register the pending download in the live bridge *before* requesting, so a fast completion update is not lost; priority 1, synchronous flag off here. |
| `optimize_storage` | Backs `clear_cache` (TDLib owns file storage; the app's own bounds apply to decoded RAM). |

## Update translation (`tg-app/src/td_live.rs`)

`Update` variants are matched in `LiveBridge::handle` and projected to
app `LiveEvent`s: new/edited messages (re-read via `get_message`),
deletions, read receipts, reactions, typing (chat title via
`get_chat`), presence, connection state (disconnect only), and file
download completion via the pending-download map. Entity offsets in
`FormattedText` are UTF-16 code units — `td_markup` converts both ways.
