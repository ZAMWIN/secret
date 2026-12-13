// Copyright 2020 - developers of the `grammers` project.
// Copyright 2021 - developers of the `tdlib-rs` project.
// Copyright 2024 - developers of the `tgt` and `tdlib-rs` projects.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.
pub mod build;
// With the `build-script` feature (vitlav ebbae74) a crate's build script
// links only this `build` module: no generated API and no tdjson linking,
// so the build script runs without the TDLib shared library present.
#[cfg(not(feature = "build-script"))]
mod generated;
#[cfg(not(feature = "build-script"))]
mod observer;
#[cfg(not(feature = "build-script"))]
mod tdjson;

#[cfg(not(feature = "build-script"))]
pub use generated::{enums, functions, types};

#[cfg(not(feature = "build-script"))]
use enums::Update;
#[cfg(not(feature = "build-script"))]
use once_cell::sync::Lazy;
#[cfg(not(feature = "build-script"))]
use serde_json::Value;
#[cfg(not(feature = "build-script"))]
use std::sync::atomic::{AtomicU32, Ordering};

#[cfg(not(feature = "build-script"))]
static EXTRA_COUNTER: AtomicU32 = AtomicU32::new(0);
#[cfg(not(feature = "build-script"))]
static OBSERVER: Lazy<observer::Observer> = Lazy::new(observer::Observer::new);

/// Create a TdLib client returning its id. Note that to start receiving
/// updates for a client you need to send at least a request with it first.
#[cfg(not(feature = "build-script"))]
pub fn create_client() -> i32 {
    tdjson::create_client()
}

/// Receive a single update or response from TdLib. If it's an update, it
/// returns a tuple with the `Update` and the associated `client_id`.
/// Note that to start receiving updates for a client you need to send
/// at least a request with it first.
/// Parse one tdjson line. Errors carry only a static class, never the
/// payload (which can be large or sensitive).
#[cfg(not(feature = "build-script"))]
fn parse_response_json(text: &str) -> Result<Value, &'static str> {
    serde_json::from_str(text).map_err(|_| "malformed_json")
}

#[cfg(not(feature = "build-script"))]
fn client_id_of(response: &Value) -> Option<i32> {
    let raw = response.get("@client_id")?.as_i64()?;
    i32::try_from(raw).ok()
}

#[cfg(not(feature = "build-script"))]
pub fn receive() -> Option<(Update, i32)> {
    let response_str = tdjson::receive(2.0)?;
    let response = match parse_response_json(&response_str) {
        Ok(response) => response,
        Err(class) => {
            log::warn!("dropping tdjson response: {class}");
            return None;
        }
    };

    match response.get("@extra") {
        Some(_) => {
            OBSERVER.notify(response);
            None
        }
        None => {
            let Some(client_id) = client_id_of(&response) else {
                log::warn!("dropping tdjson response without a numeric @client_id");
                return None;
            };
            match serde_json::from_value(response) {
                Ok(update) => Some((update, client_id)),
                Err(e) => {
                    log::warn!("dropping unparseable tdjson update: {e}");
                    None
                }
            }
        }
    }
}

#[cfg(not(feature = "build-script"))]
pub(crate) async fn send_request(client_id: i32, mut request: Value) -> Value {
    let extra = EXTRA_COUNTER.fetch_add(1, Ordering::Relaxed);
    request["@extra"] = Value::Number(extra.into());

    let receiver = OBSERVER.subscribe(extra);
    tdjson::send(client_id, request.to_string());

    match receiver.await {
        Ok(response) => response,
        Err(_) => {
            log::warn!("tdjson request sender dropped");
            Value::Null
        }
    }
}

/// Run a synchronous local TDLib query (`td_execute`) and return its
/// direct JSON response. This bypasses the async `@extra` observer:
/// use it only for local-only methods that answer immediately and
/// synchronously (e.g. `getTextEntities`). An error payload is
/// returned as-is; `None` means no usable response (malformed JSON
/// or a null pointer from tdjson). Additive API (lib-session-1, L4);
/// generated typed functions remain the async path.
#[cfg(not(feature = "build-script"))]
pub fn execute(client_id: i32, request: Value) -> Option<Value> {
    let text = tdjson::execute(client_id, &request.to_string())?;
    match parse_response_json(&text) {
        Ok(value) => Some(value),
        Err(class) => {
            log::warn!("dropping td_execute response: {class}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{client_id_of, parse_response_json};
    use serde_json::json;

    #[test]
    fn malformed_lines_are_classified_without_panicking() {
        assert_eq!(parse_response_json("not json"), Err("malformed_json"));
        assert_eq!(parse_response_json(""), Err("malformed_json"));
        assert!(parse_response_json(r#"{"@type":"ok"}"#).is_ok());
    }

    #[test]
    fn client_ids_must_be_present_numbers() {
        assert_eq!(client_id_of(&json!({"@client_id": 7})), Some(7));
        assert_eq!(client_id_of(&json!({})), None);
        assert_eq!(client_id_of(&json!({"@client_id": "7"})), None);
    }

    /// Compile pin (docs/lib/COMPATIBILITY.md): every name the tg-rs
    /// client uses must keep compiling. Adding a name to the client
    /// means adding it here in the same change.
    #[test]
    fn client_used_surface_compiles() {
        fn pin<T>() {}
        use crate::{enums, functions, types};
        // functions (52)
        let _ = functions::add_chat_to_list;
        let _ = functions::add_message_reaction;
        let _ = functions::add_proxy;
        let _ = functions::check_authentication_code;
        let _ = functions::check_authentication_password;
        let _ = functions::close_chat;
        let _ = functions::create_chat_folder;
        let _ = functions::delete_chat;
        let _ = functions::delete_chat_folder;
        let _ = functions::delete_chat_history;
        let _ = functions::delete_messages;
        let _ = functions::disable_proxy;
        let _ = functions::download_file;
        let _ = functions::edit_chat_folder;
        let _ = functions::edit_message_text;
        let _ = functions::edit_proxy;
        let _ = functions::forward_messages;
        let _ = functions::get_authorization_state;
        let _ = functions::get_chat;
        let _ = functions::get_chat_folder;
        let _ = functions::get_chat_history;
        let _ = functions::get_chat_pinned_message;
        let _ = functions::get_chats;
        let _ = functions::get_me;
        let _ = functions::get_message;
        let _ = functions::get_message_available_reactions;
        let _ = functions::get_option;
        let _ = functions::get_proxies;
        let _ = functions::get_stickers;
        let _ = functions::get_user;
        let _ = functions::get_user_full_info;
        let _ = functions::load_chats;
        let _ = functions::log_out;
        let _ = functions::open_chat;
        let _ = functions::optimize_storage;
        let _ = functions::pin_chat_message;
        let _ = functions::remove_message_reaction;
        let _ = functions::remove_proxy;
        let _ = functions::reorder_chat_folders;
        let _ = functions::request_qr_code_authentication;
        let _ = functions::search_chat_messages;
        let _ = functions::search_messages;
        let _ = functions::send_chat_action;
        let _ = functions::send_message;
        let _ = functions::set_authentication_phone_number;
        let _ = functions::set_chat_notification_settings;
        let _ = functions::set_log_verbosity_level;
        let _ = functions::set_message_sender_block_list;
        let _ = functions::set_tdlib_parameters;
        let _ = functions::toggle_chat_is_pinned;
        let _ = functions::unpin_chat_message;
        let _ = functions::view_messages;
        // types (56)
        pin::<types::AddedProxy>();
        pin::<types::AnimatedEmoji>();
        pin::<types::Audio>();
        pin::<types::AvailableReaction>();
        pin::<types::AvailableReactions>();
        pin::<types::Chat>();
        pin::<types::ChatFolder>();
        pin::<types::ChatFolderIcon>();
        pin::<types::ChatFolderInfo>();
        pin::<types::ChatFolderName>();
        pin::<types::ChatListFolder>();
        pin::<types::ChatNotificationSettings>();
        pin::<types::ChatTypeBasicGroup>();
        pin::<types::ChatTypePrivate>();
        pin::<types::ChatTypeSecret>();
        pin::<types::ChatTypeSupergroup>();
        pin::<types::Document>();
        pin::<types::Error>();
        pin::<types::File>();
        pin::<types::FormattedText>();
        pin::<types::Gift>();
        pin::<types::InputFileLocal>();
        pin::<types::InputFileRemote>();
        pin::<types::InputMessageDocument>();
        pin::<types::InputMessageReplyToMessage>();
        pin::<types::InputMessageSticker>();
        pin::<types::InputMessageText>();
        pin::<types::Message>();
        pin::<types::MessageAnimatedEmoji>();
        pin::<types::MessageAudio>();
        pin::<types::MessageDocument>();
        pin::<types::MessagePhoto>();
        pin::<types::MessageReaction>();
        pin::<types::MessageReactions>();
        pin::<types::MessageReplyToMessage>();
        pin::<types::MessageSenderChat>();
        pin::<types::MessageSenderUser>();
        pin::<types::MessageText>();
        pin::<types::MessageVideoNote>();
        pin::<types::MessageVoiceNote>();
        pin::<types::Photo>();
        pin::<types::PhotoSize>();
        pin::<types::Proxy>();
        pin::<types::ProxyTypeMtproto>();
        pin::<types::ProxyTypeSocks5>();
        pin::<types::ReactionTypeCustomEmoji>();
        pin::<types::ReactionTypeEmoji>();
        pin::<types::RemoteFile>();
        pin::<types::Sticker>();
        pin::<types::StickerFullTypeCustomEmoji>();
        pin::<types::TextEntity>();
        pin::<types::TextEntityTypeTextUrl>();
        pin::<types::TextQuote>();
        pin::<types::UpdateAuthorizationState>();
        pin::<types::VideoNote>();
        pin::<types::VoiceNote>();
        // enums (38)
        pin::<enums::AddedProxies>();
        pin::<enums::AuthorizationState>();
        pin::<enums::AvailableReactions>();
        pin::<enums::BlockList>();
        pin::<enums::Chat>();
        pin::<enums::ChatAction>();
        pin::<enums::ChatFolder>();
        pin::<enums::ChatFolderInfo>();
        pin::<enums::ChatList>();
        pin::<enums::ChatType>();
        pin::<enums::Chats>();
        pin::<enums::ConnectionState>();
        pin::<enums::File>();
        pin::<enums::FoundChatMessages>();
        pin::<enums::FoundMessages>();
        pin::<enums::InputFile>();
        pin::<enums::InputMessageContent>();
        pin::<enums::InputMessageReplyTo>();
        pin::<enums::Message>();
        pin::<enums::MessageContent>();
        pin::<enums::MessageReplyTo>();
        pin::<enums::MessageSender>();
        pin::<enums::MessageSendingState>();
        pin::<enums::Messages>();
        pin::<enums::OptionValue>();
        pin::<enums::ProxyType>();
        pin::<enums::ReactionType>();
        pin::<enums::StickerFormat>();
        pin::<enums::StickerFullType>();
        pin::<enums::StickerType>();
        pin::<enums::Stickers>();
        pin::<enums::StorageStatistics>();
        pin::<enums::TextEntityType>();
        pin::<enums::Update>();
        pin::<enums::User>();
        pin::<enums::UserFullInfo>();
        pin::<enums::UserStatus>();
        pin::<enums::UserType>();
        // root entry points
        pin::<fn() -> i32>();
        let _ = super::create_client;
        let _ = super::receive;
        let _ = super::execute;
    }

    const GIFT_NO_BACKGROUND: &str = r#"{"@type":"gift","id":"1","publisher_chat_id":0,"sticker":{"@type":"sticker","id":"2","set_id":"3","width":512,"height":512,"emoji":"x","format":{"@type":"stickerFormatTgs"},"full_type":{"@type":"stickerFullTypeCustomEmoji","custom_emoji_id":"2","needs_repainting":false},"thumbnail":null,"sticker":{"@type":"file","id":4,"size":1,"expected_size":1,"local":{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":false,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0},"remote":{"@type":"remoteFile","id":"","unique_id":"","is_uploading_active":false,"is_uploading_completed":false,"uploaded_size":0}}},"star_count":25,"default_sell_star_count":21,"upgrade_star_count":0,"upgrade_variant_count":0,"has_colors":false,"is_for_birthday":true,"is_premium":false,"next_send_date":0,"first_send_date":0,"last_send_date":0}"#;

    #[test]
    fn gift_without_background_parses_as_none() {
        // tdjson 1.8.61 omits `background` for gifts without one; the
        // doc-fix (vitlav 1ce743a pattern) makes the field optional.
        let gift: crate::types::Gift =
            serde_json::from_str(GIFT_NO_BACKGROUND).expect("gift without background parses");
        assert_eq!(gift.id, 1);
        assert!(gift.background.is_none());
    }

    #[test]
    fn unknown_update_type_is_preserved_and_round_trips() {
        // L1 drift tolerance: a future tdjson `@type` must not fail
        // the update stream; it is kept verbatim and serializes back.
        let raw = r#"{"@type":"updateBrandNewThing","x":1,"nested":{"y":[true,null]}}"#;
        let update: crate::enums::Update =
            serde_json::from_str(raw).expect("unknown update parses as Unknown");
        let crate::enums::Update::Unknown(value) = update else {
            panic!("expected Unknown, got {update:?}");
        };
        assert_eq!(
            value,
            serde_json::json!({"@type":"updateBrandNewThing","x":1,"nested":{"y":[true,null]}})
        );
        let back = serde_json::to_value(crate::enums::Update::Unknown(value))
            .expect("unknown update serializes");
        assert_eq!(
            back,
            serde_json::json!({"@type":"updateBrandNewThing","x":1,"nested":{"y":[true,null]}})
        );
    }

    #[test]
    fn known_update_still_parses_as_its_variant() {
        let update: crate::enums::Update = serde_json::from_str(
            r#"{"@type":"updateConnectionState","state":{"@type":"connectionStateReady"}}"#,
        )
        .expect("known update parses");
        assert!(matches!(
            update,
            crate::enums::Update::ConnectionState(ref u)
                if matches!(u.state, crate::enums::ConnectionState::Ready)
        ));
        // Serialize round-trip for a known variant goes through the tag.
        let back = serde_json::to_string(&update).expect("known update serializes");
        assert!(back.contains("updateConnectionState"), "{back}");
        assert!(back.contains("connectionStateReady"), "{back}");
    }

    #[test]
    fn missing_builtin_field_defaults_instead_of_failing() {
        // L1: omitting a builtin (int53) field yields the zero value.
        let without_star_count = GIFT_NO_BACKGROUND.replace(r#""star_count":25,"#, "");
        let gift: crate::types::Gift =
            serde_json::from_str(&without_star_count).expect("missing builtin field defaults");
        assert_eq!(gift.star_count, 0);
    }

    #[test]
    fn extra_unknown_fields_are_ignored() {
        let with_extra = GIFT_NO_BACKGROUND.replace(
            r#""first_send_date":0,"last_send_date":0}"#,
            r#""first_send_date":0,"last_send_date":0,"brand_new_field":{"@type":"somethingNew"}}"#,
        );
        let gift: crate::types::Gift =
            serde_json::from_str(&with_extra).expect("extra field ignored");
        assert_eq!(gift.id, 1);
    }

    #[test]
    fn mistyped_field_is_an_err_not_a_panic() {
        // L1: type incompatibility surfaces as Err (never panic).
        let mistyped = GIFT_NO_BACKGROUND.replace(r#""star_count":25"#, r#""star_count":"lots""#);
        let result: Result<crate::types::Gift, _> = serde_json::from_str(&mistyped);
        assert!(result.is_err(), "mistyped builtin field must error");
    }

    #[test]
    fn gift_with_background_parses_as_some() {
        let with_background = GIFT_NO_BACKGROUND.replace(
            r#""first_send_date":0,"last_send_date":0}"#,
            r#""background":{"@type":"giftBackground","center_color":1,"edge_color":2,"text_color":3},"first_send_date":0,"last_send_date":0}"#,
        );
        let gift: crate::types::Gift =
            serde_json::from_str(&with_background).expect("gift with background parses");
        assert!(gift.background.is_some());
    }
}
