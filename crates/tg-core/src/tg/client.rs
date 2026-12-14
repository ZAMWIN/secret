//! High-level wrapper around `grammers-client`.
//!
//! The UI never calls grammers directly: it works with the plain [`DialogInfo`]
//! and [`MessageInfo`] snapshots produced here.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use anyhow::{Context as _, Result};
use grammers_client::client::DialogIter;
use grammers_client::media::Media;
use grammers_client::message::Message;
use grammers_client::peer::{Dialog as PeerDialog, Peer};
use grammers_client::session::types::{PeerId, PeerKind, PeerRef};
use grammers_client::{tl, Client};

use crate::tg::downloader::{self, DownloadableMessage, MediaRef};
use crate::utils::{date_format, text_parser};

/// Reply targets fetched alongside one history page, at most.
const MAX_REPLY_PREVIEWS: usize = 32;

/// Stable UI key that preserves Telegram's full-width id and peer kind.
#[must_use]
pub fn chat_key(peer: PeerId) -> String {
    peer.bot_api_dialog_id()
        .map_or_else(|| "self".into(), |id| id.to_string())
}

/// A conversation as shown in the dialog list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogInfo {
    /// Chat title (peer name), or an empty string when unavailable.
    pub title: String,
    /// Number of unread messages reported by Telegram.
    pub unread_count: i32,
    /// Text, or a placeholder, of the last message in the chat.
    pub preview: String,
    /// Localized date of the last message, as shown in the dialog list.
    pub date: String,
    /// Raw TL `date` of the last message, in seconds since the epoch.
    pub date_ts: i32,
    /// Reference used to request this chat's message history.
    pub peer: PeerRef,
    /// Highest outgoing message id already read by the peer (TL dialog field).
    pub read_outbox_max_id: i32,
    /// Small profile photo bytes, or `None` until requested by the UI.
    pub photo: Option<super::pixels::Pixels>,
    /// Whether Telegram marks this conversation as pinned.
    pub is_pinned: bool,
    /// Whether this conversation lives in the archive folder (`folder_id = 1`).
    pub is_archived: bool,
    /// Telegram category used when evaluating folder rules.
    pub kind: DialogKind,
    /// True when this chat is muted independently of other chats.
    pub muted: bool,
    /// A manually marked unread chat can have zero unread messages.
    pub unread_mark: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum DialogKind {
    #[default]
    User,
    Saved,
    Contact,
    Bot,
    Group,
    Channel,
}

impl DialogKind {
    #[must_use]
    pub fn of(peer: &Peer) -> Self {
        match peer {
            Peer::User(user) if user.is_self() => Self::Saved,
            Peer::User(user) if user.is_bot() => Self::Bot,
            Peer::User(user) if user.contact() => Self::Contact,
            Peer::User(_) => Self::User,
            Peer::Group(_) | Peer::Community(_) => Self::Group,
            Peer::Channel(_) => Self::Channel,
        }
    }
}

/// A user-defined chat filter ("folder") returned by Telegram.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FolderInfo {
    /// Filter id; `0` is the implicit "All chats" folder.
    pub id: i32,
    /// Title as stored in the filter.
    pub title: String,
    /// Explicitly included conversations.
    pub include_peers: Vec<PeerId>,
    /// Explicitly excluded conversations.
    pub exclude_peers: Vec<PeerId>,
    /// Explicit pins, in the order set by Telegram.
    pub pinned_peers: Vec<PeerId>,
    pub contacts: bool,
    pub non_contacts: bool,
    pub bots: bool,
    pub exclude_muted: bool,
    pub exclude_read: bool,
    /// Whether this filter includes small groups by kind.
    pub groups: bool,
    /// Whether this filter includes channels by kind.
    pub broadcasts: bool,
    /// Whether archived conversations are excluded by the filter.
    pub exclude_archived: bool,
}

/// A single message as shown in the chat pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageInfo {
    /// Message text, or a placeholder for media-only messages.
    pub text: String,
    /// Message text with Telegram entities rendered as Slint Markdown.
    pub rich_text: String,
    /// `true` when the current user sent the message.
    pub is_outgoing: bool,
    /// Sender identity for grouping consecutive bubbles, when Telegram includes it.
    pub sender: Option<PeerId>,
    /// Display name for the sender, when it is available in the peer cache.
    pub sender_name: Option<String>,
    /// Unix timestamp of the message, taken from the TL `date` field.
    pub date: i32,
    /// Server message id; negative for optimistic local messages.
    pub id: i32,
    /// Local nonce correlating an optimistic bubble with its server copy.
    pub random_id: i64,
    /// Target of a reply in this conversation.
    pub reply_to: Option<i32>,
    /// Sender and text of the replied-to message when it was fetched separately.
    pub reply_preview: Option<ReplyPreview>,
    /// A pending send can be retried with its original nonce after failure.
    pub failed: bool,
    /// Whether a read receipt exists (meaningful for outgoing messages only).
    pub is_read: bool,
    /// `true` when the message was edited after it was sent.
    pub edited: bool,
    /// Emoji reactions with their counters.
    pub reactions: Vec<ReactionInfo>,
    /// Downloadable photo or sticker attached to this message, if any.
    pub media: Option<MediaRef>,
    /// Cached copy of the attachment, or `None` until it is downloaded.
    pub media_path: Option<PathBuf>,
}

/// One emoji reaction and how many people chose it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionInfo {
    /// The emoji itself.
    pub emoji: String,
    /// Number of accounts that reacted with it.
    pub count: i32,
    /// Whether the logged-in account reacted with it.
    pub chosen: bool,
}

/// Sender and text of a replied-to message fetched outside the current page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyPreview {
    /// Display name of the original sender.
    pub sender: String,
    /// Original text, or the media placeholder.
    pub text: String,
}

/// One page of dialogs and whether the server has no more to deliver.
pub struct DialogPage {
    /// Conversations in this page, pinned first.
    pub dialogs: Vec<DialogInfo>,
    /// `true` once the underlying iterator is exhausted.
    pub exhausted: bool,
}

/// Create a paged iterator over the account's dialogs.
#[must_use]
pub fn new_dialog_iter(client: &Client) -> DialogIter {
    // Grammers batches RPCs internally; its .limit() caps the entire cursor.
    client.iter_dialogs()
}

/// Fetch the next page of dialogs from an iterator kept by the caller.
///
/// Keeping the iterator alive preserves Telegram's `offset_date`/`offset_id`
/// cursor between requests, so each scroll loads genuinely older chats.
///
/// # Errors
///
/// Returns an error when a `messages.getDialogs` request fails.
pub async fn list_dialogs(iter: &mut DialogIter, count: usize) -> Result<DialogPage> {
    let mut result = Vec::with_capacity(count);
    let mut exhausted = false;

    while result.len() < count {
        let started = crate::perf::start();
        let next = iter.next().await;
        crate::perf::record("dialog_iter_next", started);
        if let Some(dialog) = next.context("fetch dialogs")? {
            if let Some(info) = dialog_info(&dialog) {
                result.push(info);
            }
        } else {
            exhausted = true;
            break;
        }
    }

    // Pinned chats first; within each group, newest conversation first.
    result.sort_by(|a, b| {
        b.0.is_pinned.cmp(&a.0.is_pinned).then_with(|| {
            if a.0.is_pinned {
                std::cmp::Ordering::Equal
            } else {
                b.1.cmp(&a.1)
            }
        })
    });

    Ok(DialogPage {
        dialogs: result.into_iter().map(|(info, _)| info).collect(),
        exhausted,
    })
}

/// Build one dialog snapshot, skipping folder placeholder entries.
fn dialog_info(dialog: &PeerDialog) -> Option<(DialogInfo, i32)> {
    let tl::enums::Dialog::Dialog(raw) = &dialog.raw else {
        return None;
    };
    let tl::enums::PeerNotifySettings::Settings(notify) = &raw.notify_settings;
    let peer = dialog.peer();
    let last_date = dialog
        .last_message
        .as_ref()
        .map(date_timestamp)
        .unwrap_or_default();
    Some((
        DialogInfo {
            title: peer.name().unwrap_or_default().to_owned(),
            unread_count: unread_count(&dialog.raw),
            preview: dialog
                .last_message
                .as_ref()
                .map(message_text)
                .unwrap_or_default(),
            date: date_format::format_dialogs_date(last_date),
            date_ts: last_date,
            peer: dialog.peer_ref(),
            read_outbox_max_id: read_outbox_max_id(&dialog.raw),
            photo: None,
            is_pinned: is_pinned(&dialog.raw),
            is_archived: is_archived(&dialog.raw),
            kind: DialogKind::of(peer),
            muted: notify
                .mute_until
                .is_some_and(|until| i64::from(until) > chrono::Utc::now().timestamp()),
            unread_mark: raw.unread_mark,
        },
        last_date,
    ))
}

/// Load the user's chat filters; the implicit default folder is omitted.
///
/// # Errors
///
/// Returns an error when `messages.getDialogFilters` fails.
pub async fn list_folders(client: &Client) -> Result<Vec<FolderInfo>> {
    Ok(parse_filters(raw_folders(client).await?))
}

async fn raw_folders(client: &Client) -> Result<tl::types::messages::DialogFilters> {
    let result = client
        .invoke(&tl::functions::messages::GetDialogFilters {})
        .await
        .context("fetch dialog filters")?;
    match result {
        tl::enums::messages::DialogFilters::Filters(filters) => Ok(filters),
    }
}

/// Set a custom folder pin while preserving the server's other filter fields.
///
/// # Errors
/// Fails if the folder or peer cannot be updated.
pub async fn pin_in_folder(
    client: &Client,
    id: i32,
    peer: PeerRef,
    pin: bool,
    own_chat: bool,
) -> Result<Vec<FolderInfo>> {
    let mut filters = raw_folders(client).await?;
    let target = filters
        .filters
        .iter_mut()
        .find(|row| match row {
            tl::enums::DialogFilter::Filter(row) => row.id == id,
            tl::enums::DialogFilter::Chatlist(row) => row.id == id,
            tl::enums::DialogFilter::Default => false,
        })
        .context("folder no longer exists")?;
    let (pins, included) = match target {
        tl::enums::DialogFilter::Filter(row) => (&mut row.pinned_peers, &mut row.include_peers),
        tl::enums::DialogFilter::Chatlist(row) => (&mut row.pinned_peers, &mut row.include_peers),
        tl::enums::DialogFilter::Default => anyhow::bail!("default folder uses regular chat pins"),
    };
    let matches = |value: &tl::enums::InputPeer| {
        let id = PeerRef::from(value.clone()).id;
        id == peer.id || (own_chat && id == PeerId::self_user())
    };
    let was_pinned = pins.iter().any(matches);
    if was_pinned != pin {
        if pin {
            pins.insert(0, peer.into());
        } else {
            pins.retain(|value| !matches(value));
            if !included.iter().any(matches) {
                included.push(peer.into());
            }
        }
        let rpc = tl::functions::messages::UpdateDialogFilter {
            id,
            filter: Some(target.clone()),
        };
        anyhow::ensure!(
            client.invoke(&rpc).await.context("save folder pin")?,
            "Telegram did not change the folder pin"
        );
    }
    Ok(parse_filters(filters))
}

/// Translate raw TL filters into the plain folder snapshots used by the UI.
fn parse_filters(filters: tl::types::messages::DialogFilters) -> Vec<FolderInfo> {
    let mut result = Vec::with_capacity(filters.filters.len());
    for filter in filters.filters {
        match filter {
            tl::enums::DialogFilter::Filter(filter) => {
                let tl::enums::TextWithEntities::Entities(title) = filter.title;
                result.push(FolderInfo {
                    id: filter.id,
                    title: title.text,
                    include_peers: filter
                        .include_peers
                        .into_iter()
                        .map(|peer| PeerRef::from(peer).id)
                        .collect(),
                    exclude_peers: filter
                        .exclude_peers
                        .into_iter()
                        .map(|peer| PeerRef::from(peer).id)
                        .collect(),
                    pinned_peers: filter
                        .pinned_peers
                        .into_iter()
                        .map(|peer| PeerRef::from(peer).id)
                        .collect(),
                    contacts: filter.contacts,
                    non_contacts: filter.non_contacts,
                    bots: filter.bots,
                    exclude_muted: filter.exclude_muted,
                    exclude_read: filter.exclude_read,
                    groups: filter.groups,
                    broadcasts: filter.broadcasts,
                    exclude_archived: filter.exclude_archived,
                });
            }
            tl::enums::DialogFilter::Chatlist(filter) => {
                let tl::enums::TextWithEntities::Entities(title) = filter.title;
                result.push(FolderInfo {
                    id: filter.id,
                    title: title.text,
                    include_peers: filter
                        .include_peers
                        .into_iter()
                        .map(|peer| PeerRef::from(peer).id)
                        .collect(),
                    pinned_peers: filter
                        .pinned_peers
                        .into_iter()
                        .map(|peer| PeerRef::from(peer).id)
                        .collect(),
                    ..FolderInfo::default()
                });
            }
            tl::enums::DialogFilter::Default => {}
        }
    }
    result
}

/// The logged-in user's profile snapshot.
pub struct ProfileInfo {
    /// Display name built from first and last name.
    pub name: String,
    /// Public `@username`, or an empty string when unset.
    pub username: String,
    /// Telegram's numeric user ID, kept as text for lossless display and copy.
    pub id: String,
    /// The account's phone, if Telegram returned it.
    pub phone: String,
    /// Cached profile photo bytes, or `None` when unavailable.
    pub photo: Option<super::pixels::Pixels>,
}

impl std::fmt::Debug for ProfileInfo {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProfileInfo")
            .finish_non_exhaustive()
    }
}

/// Fetch the current account's profile for the settings screen.
///
/// # Errors
///
/// Returns an error when `users.getSelf` fails.
pub async fn get_profile(client: &Client) -> Result<ProfileInfo> {
    let me = client.get_me().await.context("fetch own profile")?;
    let id = me.id();
    let mut profile = ProfileInfo {
        name: me.full_name(),
        username: me.username().unwrap_or_default().to_owned(),
        id: chat_key(id),
        phone: me
            .phone()
            .filter(|phone| !phone.is_empty())
            .map_or_else(String::new, |phone| {
                format!("+{}", phone.trim_start_matches('+'))
            }),
        photo: None,
    };
    profile.photo = load_avatar(client, &Peer::User(me), id).await;
    Ok(profile)
}

/// Path of the cached avatar version for a peer and profile-photo id.
fn avatar_file(id: PeerId, photo_id: i64) -> Result<PathBuf> {
    let peer_id = id
        .bot_api_dialog_id()
        .context("peer id has no Bot API dialog id")?;
    let cache_dir = downloader::media_cache_dir().context("avatar cache directory unavailable")?;
    Ok(cache_dir.join(format!("avatar-{peer_id}-{photo_id}.jpg")))
}

/// Load a small profile photo, downloading it once into a disk cache.
///
/// A missing photo, a failed download or an unreadable cache entry simply
/// yields `None`; the UI falls back to the letter avatar.
pub(crate) async fn load_avatar(
    client: &Client,
    peer: &Peer,
    id: PeerId,
) -> Option<super::pixels::Pixels> {
    load_avatar_data(client, peer, id).await.ok().flatten()
}

/// Download and decode a peer avatar after its row or message becomes visible.
///
/// # Errors
///
/// Returns an error when the peer cannot be resolved, or its photo cannot be
/// downloaded or decoded.
pub async fn load_avatar_for_peer(
    client: &Client,
    reference: PeerRef,
) -> Result<Option<super::pixels::Pixels>> {
    let peer = client
        .resolve_peer(reference)
        .await
        .context("resolve avatar peer")?;
    load_avatar_data(client, &peer, peer.id()).await
}

async fn load_avatar_data(
    client: &Client,
    peer: &Peer,
    id: PeerId,
) -> Result<Option<super::pixels::Pixels>> {
    let Some(photo) = peer.photo(false).await.context("read peer photo")? else {
        return Ok(None);
    };
    let photo_id = match &photo.raw {
        tl::enums::InputFileLocation::InputPeerPhotoFileLocation(location) => location.photo_id,
        _ => return Ok(None),
    };
    let path = avatar_file(id, photo_id)?;
    if !tokio::fs::metadata(&path)
        .await
        .is_ok_and(|meta| meta.len() > 0)
    {
        downloader::fetch_to_cache(client, &photo, &path)
            .await
            .context("download peer avatar")?;
    }
    super::pixels::load(path, super::pixels::AVATAR_EDGE)
        .await
        .map(Some)
        .context("decode peer avatar")
}

/// One loaded chat history and the media that still needs downloading.
pub struct History {
    /// Messages in chronological order.
    pub messages: Vec<MessageInfo>,
    /// Opaque download handles for messages with a supported photo or sticker.
    pub downloads: Vec<(i32, DownloadableMessage)>,
    /// Cached sender references used for on-demand group avatar downloads.
    pub sender_peers: Vec<(i64, PeerRef)>,
}

/// Fetch up to `limit` messages from `peer`, oldest first.
///
/// When `offset_id` is set, only messages older than that id are returned;
/// this is the cursor used to extend history upwards without refetching it.
/// Sender references already in `known_senders` are reused instead of asking
/// the server again.
///
/// # Errors
/// Returns an error when the history page cannot be fetched.
pub async fn get_history(
    client: &Client,
    peer: &PeerRef,
    read_outbox_max_id: i32,
    limit: usize,
    offset_id: Option<i32>,
    known_senders: &HashMap<i64, PeerRef, impl std::hash::BuildHasher + Sync>,
) -> Result<History> {
    let mut messages = client.iter_messages(*peer).limit(limit);
    if let Some(id) = offset_id {
        messages = messages.offset_id(id);
    }
    let mut result = Vec::new();
    let mut downloads = Vec::new();
    let mut sender_peers = HashMap::new();

    loop {
        let started = crate::perf::start();
        let next = messages.next().await;
        crate::perf::record("history_iter_next", started);
        let Some(message) = next.context("fetch history")? else {
            break;
        };
        if let Some(sender_id) = message
            .sender_id()
            .filter(|sender| sender.kind() == PeerKind::User)
            .and_then(|sender| sender.bot_api_dialog_id().map(|id| (sender, id)))
        {
            if let std::collections::hash_map::Entry::Vacant(entry) =
                sender_peers.entry(sender_id.1)
            {
                if let Some(known) = known_senders.get(&sender_id.1) {
                    entry.insert(*known);
                } else {
                    let started = crate::perf::start();
                    let reference = message.sender_ref().await;
                    crate::perf::record("history_sender_ref", started);
                    if let Ok(Some(reference)) = reference {
                        entry.insert(reference);
                    }
                }
            }
        }
        let info = message_info(&message, read_outbox_max_id);
        if info.media.is_some() {
            downloads.push((message.id(), DownloadableMessage::from_message(message)));
        }
        result.push(info);
    }

    // grammers yields newest-first; the chat pane renders top-to-bottom.
    result.reverse();

    // Reply targets often sit just outside the page; fetch their text so the
    // quote is not a generic placeholder.
    let present: HashSet<i32> = result.iter().map(|info| info.id).collect();
    let mut missing: Vec<i32> = result
        .iter()
        .filter_map(|info| info.reply_to)
        .filter(|id| !present.contains(id))
        .collect();
    missing.sort_unstable();
    missing.dedup();
    missing.truncate(MAX_REPLY_PREVIEWS);
    if !missing.is_empty() {
        let started = crate::perf::start();
        let reply_messages = client.get_messages_by_id(*peer, &missing).await;
        crate::perf::record("history_reply_preview_fetch", started);
        if let Ok(found) = reply_messages {
            let previews: HashMap<i32, ReplyPreview> = found
                .into_iter()
                .flatten()
                .map(|message| {
                    let sender = message
                        .sender()
                        .and_then(display_peer_name)
                        .or_else(|| message.peer().and_then(display_peer_name))
                        .unwrap_or_else(|| "Message".into());
                    (
                        message.id(),
                        ReplyPreview {
                            sender,
                            text: message_text(&message),
                        },
                    )
                })
                .collect();
            for info in &mut result {
                if let Some(id) = info.reply_to {
                    info.reply_preview = previews.get(&id).cloned();
                }
            }
        }
    }

    Ok(History {
        messages: result,
        downloads,
        sender_peers: sender_peers.into_iter().collect(),
    })
}

/// Build a plain message snapshot from a grammers message.
///
/// Used both by history requests and by the live update stream.
pub fn message_info(message: &Message, read_outbox_max_id: i32) -> MessageInfo {
    message_snapshot(SnapshotParts {
        text: message_text(message),
        caption: message.text(),
        entities: message_entities(message),
        media: downloader::message_media_ref(message),
        id: message.id(),
        date: date_timestamp(message),
        is_outgoing: message.outgoing(),
        sender: message_sender_id(message),
        sender_name: message
            .sender()
            .and_then(display_peer_name)
            .or_else(|| message.peer().and_then(display_peer_name)),
        reply_to: message.reply_to_message_id(),
        is_read: message_is_read(message, read_outbox_max_id),
        edited: message.edit_date().is_some(),
        reactions: message_reactions(message),
    })
}

fn message_sender_id(message: &Message) -> Option<PeerId> {
    sender_id_or_channel(message.sender_id(), message.peer_id())
}

fn sender_id_or_channel(sender: Option<PeerId>, peer: PeerId) -> Option<PeerId> {
    sender.or_else(|| (peer.kind() == PeerKind::Channel).then_some(peer))
}

fn display_peer_name(peer: &Peer) -> Option<String> {
    if let Peer::User(user) = peer {
        let full_name = user.full_name();
        if !full_name.trim().is_empty() {
            return Some(full_name);
        }
    }

    peer.username()
        .filter(|username| !username.trim().is_empty())
        .map(|username| format!("@{username}"))
        .or_else(|| {
            peer.name()
                .filter(|name| !name.trim().is_empty())
                .map(str::to_owned)
        })
}

/// Entities carried by the raw TL message, or an empty slice.
fn message_entities(message: &Message) -> &[tl::enums::MessageEntity] {
    match &message.raw {
        tl::enums::Message::Empty(_) | tl::enums::Message::Service(_) => &[],
        tl::enums::Message::Message(raw) => raw.entities.as_deref().unwrap_or(&[]),
    }
}

/// Emoji reactions carried by a raw message.
fn message_reactions(message: &Message) -> Vec<ReactionInfo> {
    match &message.raw {
        tl::enums::Message::Message(raw) => raw
            .reactions
            .as_ref()
            .map(reactions_from)
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Convert a TL reactions block into plain counters, skipping unsupported kinds.
#[must_use]
pub fn reactions_from(reactions: &tl::enums::MessageReactions) -> Vec<ReactionInfo> {
    let tl::enums::MessageReactions::Reactions(block) = reactions;
    block
        .results
        .iter()
        .filter_map(|result| {
            let tl::enums::ReactionCount::Count(row) = result;
            let tl::enums::Reaction::Emoji(emoji) = &row.reaction else {
                return None;
            };
            Some(ReactionInfo {
                emoji: emoji.emoticon.clone(),
                count: row.count,
                chosen: row.chosen_order.is_some(),
            })
        })
        .collect()
}

/// Inputs needed to build one message snapshot.
struct SnapshotParts<'a> {
    text: String,
    caption: &'a str,
    entities: &'a [tl::enums::MessageEntity],
    media: Option<MediaRef>,
    id: i32,
    date: i32,
    is_outgoing: bool,
    sender: Option<PeerId>,
    sender_name: Option<String>,
    reply_to: Option<i32>,
    is_read: bool,
    edited: bool,
    reactions: Vec<ReactionInfo>,
}

/// Build the display snapshot, applying both ports at the protocol boundary.
fn message_snapshot(parts: SnapshotParts<'_>) -> MessageInfo {
    let SnapshotParts {
        text,
        caption,
        entities,
        media,
        id,
        date,
        is_outgoing,
        sender,
        sender_name,
        reply_to,
        is_read,
        edited,
        reactions,
    } = parts;
    let media_path = media.as_ref().and_then(|reference| {
        downloader::media_cache_dir()
            .and_then(|dir| downloader::cached_preview_path(&dir, reference.file_id))
    });
    MessageInfo {
        rich_text: text_parser::format_markdown(caption, entities),
        text,
        is_outgoing,
        sender,
        sender_name,
        date,
        id,
        random_id: 0,
        reply_to,
        reply_preview: None,
        failed: false,
        is_read,
        edited,
        reactions,
        media,
        media_path,
    }
}

/// Build the optimistic bubble shown before the server answers.
///
/// The same `random_id` identifies the row and the actual Telegram request.
#[must_use]
pub fn optimistic_message(text: &str, random_id: i64) -> MessageInfo {
    let date = i32::try_from(chrono::Utc::now().timestamp()).unwrap_or(i32::MAX);
    let magnitude = (random_id.unsigned_abs() % u64::from(i32::MAX as u32)).max(1);
    MessageInfo {
        text: text.to_owned(),
        rich_text: text_parser::format_markdown(text, &[]),
        is_outgoing: true,
        sender: None,
        sender_name: Some("Me".into()),
        date,
        id: -i32::try_from(magnitude).unwrap_or(1),
        random_id,
        reply_to: None,
        reply_preview: None,
        failed: false,
        is_read: false,
        edited: false,
        reactions: Vec::new(),
        media: None,
        media_path: None,
    }
}

/// Read the unread counter out of the raw dialog entry.
const fn unread_count(raw: &tl::enums::Dialog) -> i32 {
    match raw {
        tl::enums::Dialog::Dialog(dialog) => dialog.unread_count,
        tl::enums::Dialog::Folder(folder) => {
            folder.unread_muted_messages_count + folder.unread_unmuted_messages_count
        }
        tl::enums::Dialog::Community(_) => 0,
    }
}

/// Pinned flag from the raw dialog entry.
const fn is_pinned(raw: &tl::enums::Dialog) -> bool {
    match raw {
        tl::enums::Dialog::Dialog(dialog) => dialog.pinned,
        tl::enums::Dialog::Folder(folder) => folder.pinned,
        tl::enums::Dialog::Community(_) => false,
    }
}

/// Archive membership: Telegram uses `folder_id = 1` for archived chats.
fn is_archived(raw: &tl::enums::Dialog) -> bool {
    match raw {
        tl::enums::Dialog::Dialog(dialog) => dialog.folder_id == Some(1),
        tl::enums::Dialog::Folder(_) => true,
        tl::enums::Dialog::Community(_) => false,
    }
}

/// Read-to marker for outgoing messages in this conversation.
const fn read_outbox_max_id(raw: &tl::enums::Dialog) -> i32 {
    match raw {
        tl::enums::Dialog::Dialog(dialog) => dialog.read_outbox_max_id,
        tl::enums::Dialog::Folder(_) | tl::enums::Dialog::Community(_) => 0,
    }
}

/// Unix timestamp from the raw message, without extra date dependencies.
const fn date_timestamp(message: &Message) -> i32 {
    match &message.raw {
        tl::enums::Message::Empty(_) => 0,
        tl::enums::Message::Message(message) => message.date,
        tl::enums::Message::Service(message) => message.date,
    }
}

/// A sent message is read once the peer's read marker reaches its id.
const fn outgoing_is_read(id: i32, read_outbox_max_id: i32) -> bool {
    id <= read_outbox_max_id
}

/// Incoming messages never show outgoing checkmarks, so they count as read.
fn message_is_read(message: &Message, read_outbox_max_id: i32) -> bool {
    if !message.outgoing() {
        return true;
    }
    outgoing_is_read(message.id(), read_outbox_max_id)
}

/// Label used when a message has no text to display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MediaLabel {
    Sticker,
    Media,
    None,
}

/// Classify grammers media so the UI can show a stable placeholder.
const fn media_label(media: Option<&Media>) -> MediaLabel {
    match media {
        Some(Media::Sticker(_)) => MediaLabel::Sticker,
        Some(_) => MediaLabel::Media,
        None => MediaLabel::None,
    }
}

/// Prefer real text; fall back to a media placeholder when the caption is empty.
fn display_text(text: &str, label: MediaLabel) -> String {
    if !text.is_empty() {
        return text.to_owned();
    }
    match label {
        MediaLabel::Sticker => "[Sticker]".into(),
        MediaLabel::Media => "[Media]".into(),
        MediaLabel::None => String::new(),
    }
}

/// Visible text for one grammers message.
fn message_text(message: &Message) -> String {
    display_text(message.text(), media_label(message.media().as_ref()))
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use grammers_client::session::types::PeerId;
    use grammers_client::tl;

    use super::{
        avatar_file, display_text, is_archived, is_pinned, media_label, message_snapshot,
        optimistic_message, outgoing_is_read, parse_filters, read_outbox_max_id,
        sender_id_or_channel, unread_count, MediaLabel, SnapshotParts,
    };

    fn raw_dialog(
        unread: i32,
        read_outbox: i32,
        pinned: bool,
        folder: Option<i32>,
    ) -> tl::enums::Dialog {
        tl::enums::Dialog::Dialog(tl::types::Dialog {
            pinned,
            unread_mark: false,
            view_forum_as_messages: false,
            peer: tl::enums::Peer::User(tl::types::PeerUser { user_id: 1 }),
            top_message: 10,
            read_inbox_max_id: 8,
            read_outbox_max_id: read_outbox,
            unread_count: unread,
            unread_mentions_count: 0,
            unread_reactions_count: 0,
            unread_poll_votes_count: 0,
            notify_settings: tl::enums::PeerNotifySettings::Settings(
                tl::types::PeerNotifySettings {
                    show_previews: None,
                    silent: None,
                    mute_until: None,
                    ios_sound: None,
                    android_sound: None,
                    other_sound: None,
                    stories_muted: None,
                    stories_hide_sender: None,
                    stories_ios_sound: None,
                    stories_android_sound: None,
                    stories_other_sound: None,
                },
            ),
            pts: None,
            draft: None,
            folder_id: folder,
            ttl_period: None,
        })
    }

    #[test]
    fn text_wins_over_media_placeholder() {
        assert_eq!(display_text("hello", MediaLabel::Sticker), "hello");
        assert_eq!(display_text("caption", MediaLabel::Media), "caption");
    }

    #[test]
    fn media_only_messages_get_placeholders() {
        assert_eq!(display_text("", MediaLabel::Sticker), "[Sticker]");
        assert_eq!(display_text("", MediaLabel::Media), "[Media]");
        assert_eq!(display_text("", MediaLabel::None), "");
    }

    #[test]
    fn absent_media_has_no_label() {
        assert_eq!(media_label(None), MediaLabel::None);
    }

    #[test]
    fn channel_post_uses_the_channel_as_sender_when_from_id_is_absent() {
        let channel = PeerId::channel(7).expect("valid channel id");
        assert_eq!(sender_id_or_channel(None, channel), Some(channel));
    }

    #[test]
    fn group_sender_identity_takes_precedence_over_the_chat_peer() {
        let sender = PeerId::user(42).expect("valid sender id");
        let group = PeerId::chat(9).expect("valid group id");
        assert_eq!(sender_id_or_channel(Some(sender), group), Some(sender));
    }

    #[test]
    fn dialog_counters_come_from_the_raw_dialog() {
        let raw = raw_dialog(2, 9, false, None);
        assert_eq!(unread_count(&raw), 2);
        assert_eq!(read_outbox_max_id(&raw), 9);
    }

    #[test]
    fn avatar_cache_is_versioned_by_peer_and_profile_photo() {
        let path = avatar_file(PeerId::user(1).expect("valid user id"), 42).expect("avatar path");
        assert_eq!(path.file_name(), Some(OsStr::new("avatar-1-42.jpg")));
        assert_eq!(
            path.parent(),
            super::downloader::media_cache_dir().as_deref()
        );
    }

    #[test]
    fn pinned_and_archived_flags_come_from_the_dialog() {
        assert!(is_pinned(&raw_dialog(0, 0, true, None)));
        assert!(!is_pinned(&raw_dialog(0, 0, false, None)));
        assert!(is_archived(&raw_dialog(0, 0, false, Some(1))));
        assert!(!is_archived(&raw_dialog(0, 0, false, None)));
    }

    #[test]
    fn outgoing_message_is_read_only_up_to_the_marker() {
        assert!(outgoing_is_read(9, 9));
        assert!(outgoing_is_read(7, 9));
        assert!(!outgoing_is_read(10, 9));
    }

    #[test]
    fn snapshot_applies_entity_and_date_ports() {
        let entity: tl::enums::MessageEntity = tl::types::MessageEntityBold {
            offset: 0,
            length: 4,
        }
        .into();
        let snapshot = message_snapshot(SnapshotParts {
            text: "bold text".into(),
            caption: "bold text",
            entities: &[entity],
            media: None,
            id: 7,
            date: 1,
            is_outgoing: false,
            sender: None,
            sender_name: Some("Ada Lovelace".into()),
            reply_to: None,
            is_read: true,
            edited: false,
            reactions: Vec::new(),
        });
        assert_eq!(snapshot.text, "bold text");
        assert_eq!(snapshot.rich_text, "**bold** text");
        assert_eq!(snapshot.id, 7);
    }

    #[test]
    fn reactions_keep_emoji_counts_and_the_chosen_flag() {
        let reactions = tl::enums::MessageReactions::Reactions(tl::types::MessageReactions {
            min: false,
            can_see_list: false,
            reactions_as_tags: false,
            results: vec![
                tl::types::ReactionCount {
                    chosen_order: Some(1),
                    reaction: tl::types::ReactionEmoji {
                        emoticon: "👍".into(),
                    }
                    .into(),
                    count: 3,
                }
                .into(),
                tl::types::ReactionCount {
                    chosen_order: None,
                    reaction: tl::types::ReactionEmoji {
                        emoticon: "❤️".into(),
                    }
                    .into(),
                    count: 1,
                }
                .into(),
            ],
            recent_reactions: None,
            top_reactors: None,
        });

        let parsed = super::reactions_from(&reactions);

        assert_eq!(
            parsed[0],
            super::ReactionInfo {
                emoji: "👍".into(),
                count: 3,
                chosen: true
            }
        );
        assert_eq!(parsed[1].count, 1);
        assert!(!parsed[1].chosen);
    }

    #[test]
    fn unknown_reaction_kinds_are_skipped_without_panicking() {
        let reactions = tl::enums::MessageReactions::Reactions(tl::types::MessageReactions {
            min: false,
            can_see_list: false,
            reactions_as_tags: false,
            results: vec![
                tl::types::ReactionCount {
                    chosen_order: None,
                    reaction: tl::types::ReactionCustomEmoji { document_id: 5 }.into(),
                    count: 2,
                }
                .into(),
                tl::types::ReactionCount {
                    chosen_order: None,
                    reaction: tl::types::ReactionPaid {}.into(),
                    count: 1,
                }
                .into(),
            ],
            recent_reactions: None,
            top_reactors: None,
        });

        assert_eq!(super::reactions_from(&reactions).len(), 0);
    }

    #[test]
    fn an_edited_message_keeps_the_flag_in_its_snapshot() {
        let snapshot = message_snapshot(SnapshotParts {
            text: "fixed typo".into(),
            caption: "fixed typo",
            entities: &[],
            media: None,
            id: 8,
            date: 1,
            is_outgoing: false,
            sender: None,
            sender_name: None,
            reply_to: None,
            is_read: true,
            edited: true,
            reactions: Vec::new(),
        });
        assert!(snapshot.edited);
    }

    #[test]
    fn optimistic_message_has_a_negative_id_and_the_local_nonce() {
        let bubble = optimistic_message("hello", 123);
        assert!(bubble.id < 0);
        assert_eq!(bubble.random_id, 123);
        assert!(bubble.is_outgoing);
        assert_eq!(bubble.text, "hello");
    }

    fn input_user(id: i64) -> tl::enums::InputPeer {
        tl::types::InputPeerUser {
            user_id: id,
            access_hash: 0,
        }
        .into()
    }

    fn filter(id: i32, title: &str, include: Vec<tl::enums::InputPeer>) -> tl::enums::DialogFilter {
        tl::types::DialogFilter {
            contacts: false,
            non_contacts: false,
            groups: false,
            broadcasts: false,
            bots: false,
            exclude_muted: false,
            exclude_read: false,
            exclude_archived: true,
            title_noanimate: false,
            id,
            title: tl::enums::TextWithEntities::Entities(tl::types::TextWithEntities {
                text: title.into(),
                entities: Vec::new(),
            }),
            emoticon: None,
            color: None,
            pinned_peers: Vec::new(),
            include_peers: include,
            exclude_peers: Vec::new(),
        }
        .into()
    }

    #[test]
    fn parsed_filters_keep_ids_titles_and_peer_lists() {
        let folders = parse_filters(tl::types::messages::DialogFilters {
            tags_enabled: false,
            filters: vec![filter(2, "Work", vec![input_user(7)])],
        });
        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0].id, 2);
        assert_eq!(folders[0].title, "Work");
        assert_eq!(folders[0].include_peers, vec![PeerId::user(7).unwrap()]);
        assert_eq!(folders[0].exclude_peers.len(), 0);
        assert!(folders[0].exclude_archived);
    }

    #[test]
    fn default_filter_is_not_a_user_folder() {
        let folders = parse_filters(tl::types::messages::DialogFilters {
            tags_enabled: false,
            filters: vec![tl::enums::DialogFilter::Default],
        });
        assert_eq!(folders.len(), 0);
    }

    #[test]
    fn dialog_pages_are_fetched_without_a_client_side_limit() {
        let source = include_str!("client.rs");
        assert!(!source.contains(concat!("client.iter_dialogs()", ".limit(")));
    }
}
