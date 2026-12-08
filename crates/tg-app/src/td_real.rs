//! TDLib implementation of the app client boundary.
//!
//! This is the migration target for [`crate::real::RealTg`]. The sign-in
//! driver lives in `td-core`; this adapter only runs after authorization and
//! translates TDLib objects into the plain app models.

use anyhow::{bail, Result};
use td_core::TdClient;
use tdlib_rs::enums::{ChatType, MessageContent, MessageSender};
use tdlib_rs::types::{Chat as TdChat, Message as TdMessage};

use crate::client::{Acknowledgement, TgClient};
use crate::delta::{LoginStep, Profile};
use crate::model::{
    initials, sender_color, Chat, ChatId, ChatKind, DeleteScope, Folder, MediaKind, Message, MsgId,
    Preview, RasterImage, Reaction, SearchHit, SendState,
};

/// Upper bound for one dialog fetch, matching the app's dialog cap.
const DIALOG_LIMIT: i32 = 1_000;
/// Page size for search results.
const SEARCH_LIMIT: i32 = 50;

/// TDLib-backed [`TgClient`].
pub struct TdTg {
    client: TdClient,
}

impl TdTg {
    /// Wrap an authorized TDLib client.
    pub fn new(client: TdClient) -> Self {
        Self { client }
    }
}

fn td_error(error: tdlib_rs::types::Error) -> anyhow::Error {
    anyhow::anyhow!("TDLib error {}: {}", error.code, error.message)
}

impl TgClient for TdTg {
    async fn chats(&self) -> Result<Vec<Chat>> {
        let chat_ids = match tdlib_rs::functions::get_chats(None, DIALOG_LIMIT, self.client.id())
            .await
            .map_err(td_error)?
        {
            tdlib_rs::enums::Chats::Chats(chats) => chats.chat_ids,
        };
        let mut result = Vec::with_capacity(chat_ids.len());
        for id in chat_ids {
            let tdlib_rs::enums::Chat::Chat(chat) =
                tdlib_rs::functions::get_chat(id, self.client.id())
                    .await
                    .map_err(td_error)?;
            result.push(map_chat(&chat));
        }
        Ok(result)
    }

    async fn folders(&self) -> Result<Vec<Folder>> {
        Ok(vec![
            Folder {
                id: 0,
                title: "All Chats".into(),
                icon: "chats".into(),
                ..Folder::default()
            },
            Folder {
                id: 1,
                title: "Archived".into(),
                icon: "archive".into(),
                archived: true,
                ..Folder::default()
            },
        ])
    }

    async fn history(
        &self,
        chat_id: ChatId,
        offset_id: MsgId,
        limit: usize,
    ) -> Result<Vec<Message>> {
        let from = if offset_id == i64::MAX { 0 } else { offset_id };
        let response = tdlib_rs::functions::get_chat_history(
            chat_id,
            from,
            0,
            i32::try_from(limit).unwrap_or(i32::MAX),
            false,
            self.client.id(),
        )
        .await
        .map_err(td_error)?;
        let tdlib_rs::enums::Messages::Messages(messages) = response;
        let mut rows: Vec<Message> = messages
            .messages
            .into_iter()
            .flatten()
            .map(|message| map_message(&message))
            .collect();
        // TDLib returns newest first; the feed renders oldest first.
        rows.reverse();
        Ok(rows)
    }

    async fn send(&self, message: Message) -> Result<Acknowledgement> {
        let content = text_content(message.text);
        let reply = message.reply.map(|reply| {
            tdlib_rs::enums::InputMessageReplyTo::Message(
                tdlib_rs::types::InputMessageReplyToMessage {
                    message_id: reply.id,
                    quote: None,
                    checklist_task_id: 0,
                },
            )
        });
        let sent = tdlib_rs::functions::send_message(
            message.chat_id,
            None,
            reply,
            None,
            content,
            self.client.id(),
        )
        .await
        .map_err(td_error)?;
        let tdlib_rs::enums::Message::Message(sent) = sent;
        Ok(Acknowledgement {
            id: sent.id,
            date: i64::from(sent.date),
        })
    }

    async fn edit(&self, chat_id: ChatId, id: MsgId, text: String) -> Result<()> {
        tdlib_rs::functions::edit_message_text(chat_id, id, text_content(text), self.client.id())
            .await
            .map_err(td_error)?;
        Ok(())
    }

    async fn delete(&self, chat_id: ChatId, ids: Vec<MsgId>, revoke: bool) -> Result<()> {
        tdlib_rs::functions::delete_messages(chat_id, ids, revoke, self.client.id())
            .await
            .map_err(td_error)
    }

    async fn read(&self, chat_id: ChatId, id: MsgId) -> Result<()> {
        tdlib_rs::functions::view_messages(chat_id, vec![id], None, true, self.client.id())
            .await
            .map_err(td_error)
    }

    async fn typing(&self, chat_id: ChatId) -> Result<()> {
        tdlib_rs::functions::send_chat_action(
            chat_id,
            None,
            Some(tdlib_rs::enums::ChatAction::Typing),
            self.client.id(),
        )
        .await
        .map_err(td_error)
    }

    async fn search(&self, query: String) -> Result<Vec<SearchHit>> {
        let response = tdlib_rs::functions::search_messages(
            None,
            query,
            String::new(),
            SEARCH_LIMIT,
            None,
            None,
            0,
            0,
            self.client.id(),
        )
        .await
        .map_err(td_error)?;
        let tdlib_rs::enums::FoundMessages::FoundMessages(found) = response;
        self.search_hits(found.messages).await
    }

    async fn search_in_chat(&self, chat: ChatId, query: String) -> Result<Vec<SearchHit>> {
        let response = tdlib_rs::functions::search_chat_messages(
            chat,
            None,
            query,
            None,
            0,
            0,
            SEARCH_LIMIT,
            None,
            self.client.id(),
        )
        .await
        .map_err(td_error)?;
        let tdlib_rs::enums::FoundChatMessages::FoundChatMessages(found) = response;
        self.search_hits(found.messages).await
    }

    async fn profile(&self, chat_id: ChatId) -> Result<Profile> {
        let tdlib_rs::enums::Chat::Chat(chat) =
            tdlib_rs::functions::get_chat(chat_id, self.client.id())
                .await
                .map_err(td_error)?;
        let name = chat.title;
        Ok(Profile {
            chat_id,
            initials: initials(&name),
            color: accent_color(chat.accent_color_id),
            name,
            username: String::new(),
            phone: String::new(),
            bio: String::new(),
            online: false,
        })
    }

    async fn login_phone(&self, _phone: String) -> Result<LoginStep> {
        bail!("TDLib backend: sign-in is driven by the shell session")
    }

    async fn login_code(&self, _code: String) -> Result<LoginStep> {
        bail!("TDLib backend: sign-in is driven by the shell session")
    }

    async fn login_password(&self, _password: String) -> Result<LoginStep> {
        bail!("TDLib backend: sign-in is driven by the shell session")
    }

    async fn sign_out(&self) -> Result<()> {
        self.client.log_out().await
    }

    async fn request_media(&self, _chat_id: ChatId, _message_ids: Vec<MsgId>) -> Result<()> {
        bail!("TDLib backend: media downloads are not migrated yet")
    }

    async fn request_full_photo(&self, _chat_id: ChatId, _message_id: MsgId) -> Result<()> {
        bail!("TDLib backend: media downloads are not migrated yet")
    }

    async fn request_avatars(&self, _targets: Vec<crate::model::AvatarTarget>) -> Result<()> {
        bail!("TDLib backend: media downloads are not migrated yet")
    }

    async fn send_file(&self, _chat_id: ChatId, _path: std::path::PathBuf) -> Result<Message> {
        bail!("TDLib backend: file uploads are not migrated yet")
    }

    async fn forward(&self, from: ChatId, ids: Vec<MsgId>, to: ChatId) -> Result<Vec<Message>> {
        let response = tdlib_rs::functions::forward_messages(
            to,
            None,
            from,
            ids,
            None,
            false,
            false,
            self.client.id(),
        )
        .await
        .map_err(td_error)?;
        let tdlib_rs::enums::Messages::Messages(messages) = response;
        Ok(messages
            .messages
            .into_iter()
            .flatten()
            .map(|message| map_message(&message))
            .collect())
    }

    async fn react(&self, chat_id: ChatId, id: MsgId, emoji: String) -> Result<()> {
        let tdlib_rs::enums::Message::Message(message) =
            tdlib_rs::functions::get_message(chat_id, id, self.client.id())
                .await
                .map_err(td_error)?;
        let chosen = message
            .interaction_info
            .and_then(|info| info.reactions)
            .is_some_and(|reactions| {
                reactions.reactions.iter().any(|row| {
                    row.is_chosen
                        && matches!(
                            &row.r#type,
                            tdlib_rs::enums::ReactionType::Emoji(emoji_type)
                                if emoji_type.emoji == emoji
                        )
                })
            });
        let reaction =
            tdlib_rs::enums::ReactionType::Emoji(tdlib_rs::types::ReactionTypeEmoji { emoji });
        if chosen {
            tdlib_rs::functions::remove_message_reaction(chat_id, id, reaction, self.client.id())
                .await
                .map_err(td_error)
        } else {
            tdlib_rs::functions::add_message_reaction(
                chat_id,
                id,
                reaction,
                false,
                true,
                self.client.id(),
            )
            .await
            .map_err(td_error)
        }
    }

    async fn pin(&self, chat_id: ChatId, pin: bool) -> Result<()> {
        tdlib_rs::functions::toggle_chat_is_pinned(
            tdlib_rs::enums::ChatList::Main,
            chat_id,
            pin,
            self.client.id(),
        )
        .await
        .map_err(td_error)
    }

    async fn archive(&self, _chat_id: ChatId, _archive: bool) -> Result<()> {
        bail!("TDLib backend: archiving is not migrated yet")
    }

    async fn clear_cache(&self) -> Result<usize> {
        bail!("TDLib backend: cache clearing is not migrated yet")
    }
}

impl TdTg {
    async fn search_hits(&self, messages: Vec<tdlib_rs::types::Message>) -> Result<Vec<SearchHit>> {
        let mut hits = Vec::new();
        for message in messages {
            let title = match tdlib_rs::functions::get_chat(message.chat_id, self.client.id())
                .await
                .map_err(td_error)?
            {
                tdlib_rs::enums::Chat::Chat(chat) => chat.title,
            };
            hits.push(SearchHit {
                chat_id: message.chat_id,
                message_id: Some(message.id),
                title,
                snippet: content_text(&message.content),
            });
        }
        Ok(hits)
    }
}

fn text_content(text: String) -> tdlib_rs::enums::InputMessageContent {
    tdlib_rs::enums::InputMessageContent::InputMessageText(tdlib_rs::types::InputMessageText {
        text: tdlib_rs::types::FormattedText {
            text,
            entities: Vec::new(),
        },
        link_preview_options: None,
        clear_draft: false,
    })
}

/// Map one TDLib chat into the sidebar model.
pub fn map_chat(chat: &TdChat) -> Chat {
    let title = chat.title.clone();
    Chat {
        id: chat.id,
        initials: initials(&title),
        color: accent_color(chat.accent_color_id),
        avatar: None,
        title,
        kind: chat_kind(&chat.r#type),
        is_contact: false,
        is_bot: false,
        preview: chat
            .last_message
            .as_ref()
            .map(|message| preview_of(&message.content))
            .unwrap_or(Preview::Empty),
        date: chat.last_message.as_ref().map_or(0, |m| i64::from(m.date)),
        unread: u32::try_from(chat.unread_count.max(0)).unwrap_or(u32::MAX),
        pinned: chat.positions.iter().any(|position| position.is_pinned),
        muted: chat.notification_settings.mute_for > 0,
        archived: chat
            .chat_lists
            .iter()
            .any(|list| matches!(list, tdlib_rs::enums::ChatList::Archive)),
        unread_mark: chat.is_marked_as_unread,
        online: false,
        draft: String::new(),
        folders: vec![if chat
            .chat_lists
            .iter()
            .any(|list| matches!(list, tdlib_rs::enums::ChatList::Archive))
        {
            1
        } else {
            0
        }],
    }
}

fn chat_kind(chat_type: &ChatType) -> ChatKind {
    match chat_type {
        ChatType::Private(_) | ChatType::Secret(_) => ChatKind::Private,
        ChatType::BasicGroup(_) => ChatKind::Group,
        ChatType::Supergroup(group) if group.is_channel => ChatKind::Channel,
        ChatType::Supergroup(_) => ChatKind::Group,
    }
}

fn accent_color(accent_color_id: i32) -> u32 {
    let index = accent_color_id.rem_euclid(crate::model::SENDER_COLORS.len() as i32) as usize;
    crate::model::SENDER_COLORS[index]
}

/// Short sidebar preview for one message content.
fn preview_of(content: &MessageContent) -> Preview {
    match content {
        MessageContent::MessageText(text) if !text.text.text.is_empty() => {
            Preview::Text(text.text.text.clone())
        }
        MessageContent::MessagePhoto(photo) => Preview::Media {
            kind: MediaKind::Photo,
            caption: photo.caption.text.clone(),
        },
        MessageContent::MessageSticker(_) => Preview::Media {
            kind: MediaKind::Sticker,
            caption: String::new(),
        },
        MessageContent::MessageDocument(document) => Preview::Media {
            kind: MediaKind::File,
            caption: document.caption.text.clone(),
        },
        MessageContent::MessageVideo(video) => Preview::Media {
            kind: MediaKind::Video,
            caption: video.caption.text.clone(),
        },
        MessageContent::MessageAnimation(animation) => Preview::Media {
            kind: MediaKind::Gif,
            caption: animation.caption.text.clone(),
        },
        _ => Preview::Empty,
    }
}

/// Visible text of one message content.
fn content_text(content: &MessageContent) -> String {
    match content {
        MessageContent::MessageText(text) => text.text.text.clone(),
        MessageContent::MessagePhoto(photo) => photo.caption.text.clone(),
        MessageContent::MessageDocument(document) => document.caption.text.clone(),
        MessageContent::MessageVideo(video) => video.caption.text.clone(),
        MessageContent::MessageAnimation(animation) => animation.caption.text.clone(),
        MessageContent::MessageVoiceNote(note) => note.caption.text.clone(),
        _ => String::new(),
    }
}

/// Map one TDLib message into the feed model.
pub fn map_message(message: &TdMessage) -> Message {
    let sender_id = match &message.sender_id {
        MessageSender::User(user) => user.user_id,
        MessageSender::Chat(chat) => chat.chat_id,
    };
    let (text, media, media_dimensions) = message_media(&message.content);
    Message {
        id: message.id,
        chat_id: message.chat_id,
        sender_id,
        sender_name: String::new(),
        sender_color: sender_color(sender_id),
        text,
        rich_text: None,
        date: i64::from(message.date),
        outgoing: message.is_outgoing,
        state: SendState::Sent,
        reply: None,
        media,
        media_dimensions,
        media_path: None,
        edited: message.edit_date > 0,
        reactions: message
            .interaction_info
            .as_ref()
            .and_then(|info| info.reactions.as_ref())
            .map(map_reactions)
            .unwrap_or_default(),
        random_id: 0,
    }
}

/// Map TDLib reaction counters, skipping kinds the client cannot draw.
fn map_reactions(reactions: &tdlib_rs::types::MessageReactions) -> Vec<Reaction> {
    reactions
        .reactions
        .iter()
        .filter_map(|row| {
            let tdlib_rs::enums::ReactionType::Emoji(emoji) = &row.r#type else {
                return None;
            };
            Some(Reaction {
                emoji: emoji.emoji.clone(),
                count: row.total_count,
                chosen: row.is_chosen,
            })
        })
        .collect()
}

/// Text, media kind and dimensions of one message content.
fn message_media(content: &MessageContent) -> (String, Option<MediaKind>, Option<(u32, u32)>) {
    match content {
        MessageContent::MessagePhoto(photo) => {
            (photo.caption.text.clone(), Some(MediaKind::Photo), None)
        }
        MessageContent::MessageSticker(_) => ("[Sticker]".into(), Some(MediaKind::Sticker), None),
        MessageContent::MessageDocument(document) => {
            (document.caption.text.clone(), Some(MediaKind::File), None)
        }
        MessageContent::MessageVideo(video) => {
            (video.caption.text.clone(), Some(MediaKind::Video), None)
        }
        MessageContent::MessageAnimation(animation) => {
            (animation.caption.text.clone(), Some(MediaKind::Gif), None)
        }
        other => (content_text(other), None, None),
    }
}

// Keep the delete scope and raster types reachable from this module's docs.
const _: fn() = || {
    let _ = std::mem::size_of::<DeleteScope>();
    let _ = std::mem::size_of::<RasterImage>();
    let _ = std::mem::size_of::<Reaction>();
};

#[cfg(test)]
mod tests {
    use tdlib_rs::enums::ChatType;
    use tdlib_rs::types::{
        ChatTypeBasicGroup, ChatTypePrivate, ChatTypeSecret, ChatTypeSupergroup,
    };

    use super::{chat_kind, content_text, preview_of};
    use crate::model::{ChatKind, MediaKind, Preview};

    #[test]
    fn unknown_reaction_kinds_are_skipped() {
        let reactions = tdlib_rs::types::MessageReactions {
            reactions: vec![
                tdlib_rs::types::MessageReaction {
                    r#type: tdlib_rs::enums::ReactionType::Emoji(
                        tdlib_rs::types::ReactionTypeEmoji {
                            emoji: "👍".into()
                        },
                    ),
                    total_count: 2,
                    is_chosen: true,
                    used_sender_id: None,
                    recent_sender_ids: Vec::new(),
                },
                tdlib_rs::types::MessageReaction {
                    r#type: tdlib_rs::enums::ReactionType::CustomEmoji(
                        tdlib_rs::types::ReactionTypeCustomEmoji { custom_emoji_id: 5 },
                    ),
                    total_count: 1,
                    is_chosen: false,
                    used_sender_id: None,
                    recent_sender_ids: Vec::new(),
                },
            ],
            are_tags: false,
            paid_reactors: Vec::new(),
            can_get_added_reactions: false,
        };

        let mapped = super::map_reactions(&reactions);

        assert_eq!(mapped.len(), 1);
        assert_eq!(
            mapped[0],
            crate::model::Reaction {
                emoji: "👍".into(),
                count: 2,
                chosen: true
            }
        );
    }

    #[test]
    fn chat_types_map_to_the_sidebar_kinds() {
        assert_eq!(
            chat_kind(&ChatType::Private(ChatTypePrivate { user_id: 1 })),
            ChatKind::Private
        );
        assert_eq!(
            chat_kind(&ChatType::Secret(ChatTypeSecret {
                user_id: 1,
                secret_chat_id: 2,
            })),
            ChatKind::Private
        );
        assert_eq!(
            chat_kind(&ChatType::BasicGroup(ChatTypeBasicGroup {
                basic_group_id: 3,
            })),
            ChatKind::Group
        );
        assert_eq!(
            chat_kind(&ChatType::Supergroup(ChatTypeSupergroup {
                supergroup_id: 4,
                is_channel: true,
            })),
            ChatKind::Channel
        );
        assert_eq!(
            chat_kind(&ChatType::Supergroup(ChatTypeSupergroup {
                supergroup_id: 5,
                is_channel: false,
            })),
            ChatKind::Group
        );
    }

    #[test]
    fn text_and_media_previews_stay_distinct() {
        let text = tdlib_rs::types::MessageText {
            text: tdlib_rs::types::FormattedText {
                text: "hello".into(),
                entities: Vec::new(),
            },
            link_preview: None,
            link_preview_options: None,
        };
        assert_eq!(
            preview_of(&tdlib_rs::enums::MessageContent::MessageText(text)),
            Preview::Text("hello".into())
        );
        let photo = tdlib_rs::types::MessagePhoto {
            photo: tdlib_rs::types::Photo::default(),
            caption: tdlib_rs::types::FormattedText {
                text: "caption".into(),
                entities: Vec::new(),
            },
            show_caption_above_media: false,
            has_spoiler: false,
            is_secret: false,
        };
        let content = tdlib_rs::enums::MessageContent::MessagePhoto(photo);
        assert!(matches!(
            preview_of(&content),
            Preview::Media {
                kind: MediaKind::Photo,
                ..
            }
        ));
        assert_eq!(content_text(&content), "caption");
    }
}
