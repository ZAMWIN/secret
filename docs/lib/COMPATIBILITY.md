# COMPATIBILITY — client-used tdlib-rs surface (compile pin)

Inventory 2026-12-13 +04:00, from the working tree (which carries
uncommitted client-side work; counts are of this tree, not of HEAD).
Method: regex over `crates/**/*.rs` for `tdlib_rs::{functions,types,enums}::X`,
brace imports and the `types as t` test alias. Expansion pass included
`#[cfg(test)]` code. This list is the compile-pin contract: every name
below must keep compiling unchanged. A name that stops compiling is a
breaking change → proposal/shim, never a silent client edit.

## Root entry points

- `tdlib_rs::create_client()` — `crates/td-core/src/lib.rs`
- `tdlib_rs::receive()` — same file (update forwarding thread)
- `tdlib_rs::build::build(None)` — `crates/td-core/build.rs`
- `tdlib_rs::types::Error` in `td_core::call` signature bounds

Features used by the client: `download-tdlib` (td-core dependency and
build-dependency). Requirement in `crates/td-core/Cargo.toml`:
`tdlib-rs = { version = "1.4", ... }` — any new crate version must
still satisfy `1.4` (e.g. `1.4.0+td1.8.61.tg.1` does).

## Functions (52)

```
add_chat_to_list add_message_reaction add_proxy check_authentication_code
check_authentication_password close_chat create_chat_folder delete_chat
delete_chat_folder delete_chat_history delete_messages disable_proxy
download_file edit_chat_folder edit_message_text edit_proxy forward_messages
get_authorization_state get_chat get_chat_folder get_chat_history
get_chat_pinned_message get_chats get_me get_message
get_message_available_reactions get_option get_proxies get_stickers get_user
get_user_full_info load_chats log_out open_chat optimize_storage
pin_chat_message remove_message_reaction remove_proxy reorder_chat_folders
request_qr_code_authentication search_chat_messages search_messages
send_chat_action send_message set_authentication_phone_number
set_chat_notification_settings set_log_verbosity_level
set_message_sender_block_list set_tdlib_parameters toggle_chat_is_pinned
unpin_chat_message view_messages
```

## Types (56)

```
AddedProxy AnimatedEmoji Audio AvailableReaction AvailableReactions Chat
ChatFolder ChatFolderIcon ChatFolderInfo ChatFolderName ChatListFolder
ChatNotificationSettings ChatTypeBasicGroup ChatTypePrivate ChatTypeSecret
ChatTypeSupergroup Document Error File FormattedText Gift InputFileLocal
InputFileRemote InputMessageDocument InputMessageReplyToMessage
InputMessageSticker InputMessageText Message MessageAnimatedEmoji
MessageAudio MessageDocument MessagePhoto MessageReaction MessageReactions
MessageReplyToMessage MessageSenderChat MessageSenderUser MessageText
MessageVideoNote MessageVoiceNote Photo PhotoSize Proxy ProxyTypeMtproto
ProxyTypeSocks5 ReactionTypeCustomEmoji ReactionTypeEmoji RemoteFile
Sticker StickerFullTypeCustomEmoji TextEntity TextEntityTypeTextUrl
TextQuote UpdateAuthorizationState VideoNote VoiceNote
```

## Enums (38)

```
AddedProxies AuthorizationState AvailableReactions BlockList Chat ChatAction
ChatFolder ChatFolderInfo ChatList ChatType Chats ConnectionState File
FoundChatMessages FoundMessages InputFile InputMessageContent
InputMessageReplyTo Message MessageContent MessageReplyTo MessageSender
MessageSendingState Messages OptionValue ProxyType ReactionType
StickerFormat StickerFullType StickerType Stickers StorageStatistics
TextEntityType Update User UserFullInfo UserStatus UserType
```

## Compatibility notes

- lib-session-2 changed `tdlib_rs::execute` from
  `execute(client_id, request)` to `execute(request)`: tdjson 1.8.61's
  `td_execute` takes no client id. `execute` is **not** in the pin above
  (the client does not call it), so nothing downstream breaks.
- Additive and unused by the client (safe to adopt later):
  `receive_timeout`, `try_receive`, `receive_batch`,
  `logging::install` / `logging::uninstall`, `TdError`, `error_of`,
  `is_ok`, `TDLIB_VERSION`, and the `sync` module (19 typed wrappers
  over the verified synchronous requests, plus `sync::SYNC_METHODS`).
- The client uses irrefutable `let Enum::Variant(x) = ...` in many
  places (e.g. `td_real.rs`): adding a variant to a function-result
  enum is **breaking**. L1 therefore scopes the raw catch-all to the
  `Update` enum (matched with a wildcard arm in the client) — see
  DESIGN D-L1.
- `Gift` gains `background: Option<...>` in L0 (was: field removed).
  The client test `a_gift_without_background_deserializes` in
  `crates/td-core/src/lib.rs` pins the wire shape.
- Compile-pin enforcement: unit test in `vendor/tdlib-rs/src/lib.rs`
  referencing every function/type/enum above (added in L0).
