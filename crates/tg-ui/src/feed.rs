//! Chat feed with stable, renderer-measured scroll geometry.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::Arc;

use chrono::{Local, Offset as _, TimeZone as _};
use iced::widget::text::Wrapping;
use iced::widget::{
    button, column, container, image, lazy, mouse_area, operation, rich_text, row, scrollable,
    span, stack, text, Column, Row, Space,
};
use iced::{ContentFit, Element, Fill, Task};
use tg_app::model::{
    AvatarTarget, ChatKind, MediaKind, MediaLoad, Message, MessageDetail, RasterImage, SendState,
};
use tg_app::state::State;
use tg_app::text::SpanKind;

use crate::message::{ContextTarget, Message as UiMessage};
use crate::theme::{rgb, ThemeTokens};

mod cards;

const SCROLL_ID: &str = "chat-history";
const FEED_AVATAR_SIZE: u32 = 34;
const FEED_AVATAR_GUTTER: f32 = 40.0;
const MEDIA_ROW_HEIGHT: f32 = 80.0;
/// Horizontal padding around each row; the right edge keeps own bubbles
/// off the window edge.
const ROW_SIDE_PADDING: f32 = 12.0;
const ROW_RIGHT_PADDING: f32 = 20.0;
const MEDIA_OVERSCAN_ROWS: usize = 8;
const MAX_MEDIA_HEIGHT: u32 = 420;
const SENDER_LABEL_CHARS: usize = 16;

fn sender_label(name: &str) -> String {
    crate::sidebar::ellipsis(name, SENDER_LABEL_CHARS)
}

struct FeedOptions<'a> {
    account_name: Option<&'a str>,
    pinned: Option<&'a Message>,
    media_loads: &'a HashMap<i64, MediaLoad>,
    poll_selection: Option<(i64, i64, Vec<i32>)>,
    chat_width: u32,
    scale: u16,
    chat_avatar: Option<Arc<RasterImage>>,
    chat_kind: Option<ChatKind>,
    sender_avatars: Arc<HashMap<i64, Arc<RasterImage>>>,
    show_views: bool,
    show_sender_avatars: bool,
}

struct BubbleOptions<'a> {
    quote: Option<QuotePreview<'a>>,
    media_load: Option<MediaLoad>,
    selected: Option<&'a [i32]>,
    show_sender: bool,
    show_avatar: bool,
    grouped: bool,
    group_last: bool,
    scale: u16,
    width: u32,
    clock: String,
    avatar: Option<&'a Arc<RasterImage>>,
    footer_inline: bool,
    show_views: bool,
}

/// Return to the latest message. The offset starts at the bottom edge.
pub(crate) fn latest() -> Task<UiMessage> {
    operation::scroll_to(
        SCROLL_ID,
        operation::AbsoluteOffset {
            x: None,
            y: Some(0.0),
        },
    )
}

/// Bring an already-loaded message into view.
///
/// The scrollable is bottom-anchored, so the offset is the fraction of
/// total content height *below* the target. Heights come from
/// [`estimate_row_heights`], which mirrors `build_rows` (day pills,
/// grouping padding, bubble padding, sender/reply/media/text/footer/
/// reactions/signature), so tall media and long texts pull the target
/// to the right place instead of counting rows uniformly. This replaced
/// the index-fraction approximation (audit item 5 / FINISH-1 item 6).
pub(crate) fn scroll_to_message(
    state: &State,
    message_id: i64,
    chat_width: u32,
    scale: u16,
) -> Task<UiMessage> {
    let messages = state.open_messages();
    let Some(index) = messages.iter().position(|message| message.id == message_id) else {
        return Task::none();
    };
    let heights = estimate_row_heights(messages, chat_width, scale);
    let relative = height_relative_offset(&heights, index);
    operation::snap_to(
        SCROLL_ID,
        operation::RelativeOffset {
            x: None,
            y: Some(relative),
        },
    )
}

/// Bottom-anchored relative offset for `index`: share of total height
/// strictly below the target row (0 at the newest row, 1 at the oldest).
fn height_relative_offset(heights: &[f32], index: usize) -> f32 {
    let total: f32 = heights.iter().sum();
    if total <= 0.0 || heights.is_empty() {
        return 0.0;
    }
    let below: f32 = heights.iter().skip(index + 1).sum();
    (below / total).clamp(0.0, 1.0)
}

// Height estimates mirroring `build_rows`/`bubble` at the current font
// scale. Absolute sizes (11–12 px labels) stay unscaled in the renderer;
// only the body text size scales with the user's font percentage.
const ROW_DAY_PILL: f32 = 24.0;
const ROW_BUBBLE_V_PADDING: f32 = 16.0;
const ROW_SENDER_LABEL: f32 = 18.0;
const ROW_REPLY_QUOTE: f32 = 34.0;
const ROW_MEDIA_TILE: f32 = 46.0;
const ROW_FOOTER: f32 = 16.0;
const ROW_REACTIONS: f32 = 22.0;
const ROW_SIGNATURE: f32 = 15.0;

/// Estimated rendered height of every row `build_rows` would emit for
/// these messages, in order (day pill rows included as separate rows of
/// the preceding message's slot is NOT done — a day break adds its pill
/// height to that message's row, which is what the offset math needs).
fn estimate_row_heights(messages: &[Message], chat_width: u32, scale: u16) -> Vec<f32> {
    let times: Vec<_> = messages
        .iter()
        .map(|message| Local.timestamp_opt(message.date, 0).single())
        .collect();
    let day = |index: usize| times[index].map(|time| time.date_naive());
    let same_group = |left: usize, right: usize| {
        day(left) == day(right) && grouped_pair(&messages[left], &messages[right])
    };
    let font = 14.0 * f32::from(scale) / 100.0;
    let line = font * 1.35;
    messages
        .iter()
        .enumerate()
        .map(|(index, message)| {
            let grouped = index > 0 && same_group(index - 1, index);
            let bottom_pad = if grouped { 2.0 } else { 8.0 };
            let mut height = bottom_pad + ROW_BUBBLE_V_PADDING;
            if day(index).is_some() && (index == 0 || day(index) != day(index - 1)) {
                height += ROW_DAY_PILL;
            }
            if message.is_service() {
                return height + line;
            }
            if let Some(detail) = message.detail.as_deref() {
                height += cards::estimated_height(detail, line);
            }
            if !grouped && !message.outgoing {
                height += ROW_SENDER_LABEL;
            }
            if message.reply.is_some() {
                height += ROW_REPLY_QUOTE;
            }
            let text_width =
                bubble_text_width(content_width(message, chat_width, scale, 64)).max(40);
            if let Some(kind) = message.media {
                height += if kind.has_inline_preview()
                    || (kind == MediaKind::Gif && message.media_image.is_some())
                {
                    let width = if kind == MediaKind::Sticker {
                        chat_width.saturating_sub(60).max(120)
                    } else {
                        text_width
                    };
                    preview_size(message, kind, width).1 as f32
                } else {
                    ROW_MEDIA_TILE
                };
            }
            let caption_in_tile = matches!(message.media, Some(MediaKind::Audio | MediaKind::File));
            let has_text = !message.text.is_empty()
                && !is_media_placeholder(message.media, &message.text)
                && !caption_in_tile;
            let big_emoji = has_text && message.rich_text.is_none() && single_emoji(&message.text);
            let mut footer_inline = false;
            if has_text {
                if big_emoji {
                    height =
                        f32::mul_add((36.0 * f32::from(scale) / 100.0).max(font), 1.35, height);
                } else {
                    let lines = layout_core::wrap_text(&message.text, text_width, |s| {
                        measure_text(s, scale)
                    });
                    let last_width = lines
                        .last()
                        .map(|last| measure_text(last, scale))
                        .unwrap_or_default();
                    footer_inline = message.detail.is_none()
                        && message.rich_text.is_none()
                        && message.reactions.is_empty()
                        && last_width.saturating_add(64) <= text_width;
                    height = (lines.len().max(1) as f32).mul_add(line, height);
                }
            }
            if !message.reactions.is_empty() {
                height += ROW_REACTIONS;
            }
            if !footer_inline {
                height += ROW_FOOTER;
            }
            if signature_label(message).is_some() {
                height += ROW_SIGNATURE + bottom_pad;
            }
            height
        })
        .collect()
}

/// Approximate rendered width for the bubble's shrink-to-fit calculation.
///
/// Uses the shared Unicode-aware estimate at the bubble's 14 px base size
/// scaled by the user's font percentage.
#[must_use]
pub fn measure_text(text: &str, scale: u16) -> u32 {
    let font_size = (14u32.saturating_mul(u32::from(scale)) / 100).max(1);
    layout_core::text_width(text, u16::try_from(font_size).unwrap_or(u16::MAX))
}

/// Shrink-to-fit bubble width, constrained by the available chat width.
#[must_use]
pub fn bubble_width_for(text: &str, chat_width: u32, scale: u16) -> u32 {
    layout_core::bubble_width(text, chat_width, |s| measure_text(s, scale))
}

/// Upper bound on memoized bubble widths, cleared wholesale when exceeded.
const WIDTH_CACHE_CAP: usize = 4_096;

/// Width-cache key: message id, content hash, chat width, font scale and
/// footer width (the footer changes bubble geometry).
type WidthCacheKey = (i64, u64, u32, u16, u32);

thread_local! {
    static WIDTH_CACHE: RefCell<HashMap<WidthCacheKey, layout_core::BubbleGeometry>> =
        RefCell::new(HashMap::new());
}

/// Number of memoized bubble geometries on this thread (perf snapshots only).
pub(crate) fn width_cache_len() -> usize {
    WIDTH_CACHE.with(|cache| cache.borrow().len())
}

/// Memoized bubble geometry including the footer-fit decision; the footer
/// width is part of the key because view counts and ticks change it.
fn cached_bubble_geometry(
    message: &Message,
    footer_width_value: u32,
    chat_width: u32,
    scale: u16,
) -> layout_core::BubbleGeometry {
    let mut hasher = DefaultHasher::new();
    message.text.hash(&mut hasher);
    message.rich_text.hash(&mut hasher);
    let text_hash = hasher.finish();
    WIDTH_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        let key = (message.id, text_hash, chat_width, scale, footer_width_value);
        if let Some(geometry) = cache.get(&key) {
            return *geometry;
        }
        if cache.len() >= WIDTH_CACHE_CAP {
            cache.clear();
        }
        let geometry =
            layout_core::bubble_geometry(&message.text, chat_width, footer_width_value, |s| {
                measure_text(s, scale)
            });
        cache.insert(key, geometry);
        geometry
    })
}

const fn bubble_text_width(width: u32) -> u32 {
    width.saturating_sub(22)
}

/// Match the outer width to the visible content, including the fixed-size footer.
fn content_width(message: &Message, chat_width: u32, scale: u16, footer: u32) -> u32 {
    let cap = chat_width.saturating_sub(82);
    let width = match message.media {
        Some(kind @ (MediaKind::Photo | MediaKind::Sticker)) => {
            let (width, _) = preview_size(message, kind, cap.saturating_sub(22));
            let min = if kind == MediaKind::Photo && message.media_image.is_none() {
                120
            } else {
                0
            };
            width.max(min) + 22
        }
        Some(_) => 340,
        None if message.detail.is_some() => 340,
        None => {
            let geometry = cached_bubble_geometry(message, footer, chat_width, scale);
            if geometry.width <= 160 && !message.text.contains('\n') {
                let text = measure_text(&message.text, scale);
                if single_emoji(&message.text) {
                    86
                } else if message.reactions.is_empty() && message.rich_text.is_none() {
                    text.saturating_add(footer + layout_core::FOOTER_GAP + 28)
                } else {
                    text.saturating_add(30).max(82)
                }
            } else {
                geometry.width
            }
        }
    };
    width
        .max(footer + if standalone_sticker(message) { 40 } else { 26 })
        .min(cap)
}

struct QuotePreview<'a> {
    sender: String,
    snippet: String,
    image: Option<&'a Arc<RasterImage>>,
}

fn quote_preview<'a>(
    reply: &tg_app::model::Reply,
    original: Option<&'a Message>,
    account: Option<&str>,
) -> QuotePreview<'a> {
    let author = original.map_or(reply.sender.as_str(), |m| m.sender_name.as_str());
    let author = if original.is_some_and(|m| m.outgoing) && author == "Me" {
        account.filter(|s| !s.is_empty()).unwrap_or(author)
    } else if author.is_empty() {
        &reply.sender
    } else {
        author
    };
    let snippet = if reply.sender == "Message" && reply.snippet == "Original message" {
        original.map_or(reply.snippet.as_str(), |m| {
            if m.text.is_empty() || is_media_placeholder(m.media, &m.text) {
                m.media.map_or("Message", MediaKind::label)
            } else {
                &m.text
            }
        })
    } else {
        &reply.snippet
    };
    QuotePreview {
        sender: sender_label(author),
        snippet: crate::sidebar::ellipsis(&snippet.replace(['\n', '\r'], " "), 48),
        image: original.and_then(|m| m.media_image.as_ref()),
    }
}

fn is_media_placeholder(kind: Option<MediaKind>, text: &str) -> bool {
    kind.is_some() && matches!(text, "[Media]" | "[Sticker]")
}

/// Compact view counter like tdesktop's: `999`, `1K`, `69K`, `1.2M`.
fn compact_count(views: i64) -> String {
    if views < 1_000 {
        return views.to_string();
    }
    if views < 1_000_000 {
        return compact_scaled(views, 1_000, "K");
    }
    compact_scaled(views, 1_000_000, "M")
}

fn compact_scaled(views: i64, divisor: i64, suffix: &str) -> String {
    let whole = views / divisor;
    let tenth = (views % divisor) * 10 / divisor;
    if tenth == 0 {
        format!("{whole}{suffix}")
    } else {
        format!("{whole}.{tenth}{suffix}")
    }
}

/// Convert Iced's bottom-anchored relative offset (0 = newest/bottom,
/// 1 = oldest/top) into the top-origin progress the feed logic expects.
/// Non-finite reports (empty extent) read as the bottom, never the top.
fn from_top_progress(relative_y: f32) -> f32 {
    if relative_y.is_finite() {
        (1.0 - relative_y).clamp(0.0, 1.0)
    } else {
        1.0
    }
}

/// True when the whole (trimmed) text is one emoji grapheme cluster,
/// including ZWJ sequences, skin tones, flags and variation selectors.
fn single_emoji(text: &str) -> bool {
    const fn is_emoji_base(codepoint: u32) -> bool {
        matches!(
            codepoint,
            0x1f000..=0x1faff
                | 0x2600..=0x27bf
                | 0x2300..=0x23ff
                | 0x25aa..=0x25ab
                | 0x25b6
                | 0x25c0
                | 0x2934..=0x2935
                | 0x2b05..=0x2b07
                | 0x2b1b..=0x2b1c
                | 0x2b50
                | 0x2b55
                | 0x3030
                | 0x303d
                | 0x3297
                | 0x3299
        )
    }
    const fn is_extension(codepoint: u32) -> bool {
        matches!(
            codepoint,
            0x0300..=0x036f
                | 0x1ab0..=0x1aff
                | 0x1dc0..=0x1dff
                | 0x20d0..=0x20ff
                | 0xfe00..=0xfe0f
                | 0x1f3fb..=0x1f3ff
                | 0xe0100..=0xe01ef
        )
    }
    let text = text.trim();
    if text.is_empty() {
        return false;
    }
    let mut clusters = 0u32;
    let mut has_emoji = false;
    let mut previous: Option<char> = None;
    let mut regional_in_cluster = 0u32;
    for ch in text.chars() {
        let codepoint = ch as u32;
        let is_regional = matches!(codepoint, 0x1f1e6..=0x1f1ff);
        let extension = is_extension(codepoint);
        if !extension && codepoint != 0x200d && !is_emoji_base(codepoint) {
            return false;
        }
        if !extension && is_emoji_base(codepoint) {
            has_emoji = true;
        }
        let joins_previous = extension
            || codepoint == 0x200d
            || previous == Some('\u{200d}')
            || (is_regional && regional_in_cluster % 2 == 1);
        if !joins_previous {
            clusters += 1;
            if clusters > 1 {
                return false;
            }
            regional_in_cluster = 0;
        }
        if is_regional {
            regional_in_cluster += 1;
        }
        previous = Some(ch);
    }
    has_emoji && clusters == 1
}

/// Estimated rendered width of the footer elements for one message.
fn footer_width(message: &Message, clock: &str, _scale: u16, show_views: bool) -> u32 {
    // Footer text uses fixed 10–12 px fonts at every body scale.
    let font_px = 13;
    let mut parts: Vec<String> = Vec::new();
    if message.edited {
        parts.push("edited".into());
    }
    if show_views && message.views > 0 {
        parts.push(format!("👁 {}", compact_count(message.views)));
    }
    parts.push(clock.to_owned());
    if message.outgoing {
        parts.push(send_mark(message.state).to_owned());
    }
    let text_width: u32 = parts
        .iter()
        .map(|part| layout_core::text_width(part, font_px))
        .sum();
    let gaps = 4u32.saturating_mul(parts.len().saturating_sub(1) as u32);
    text_width.saturating_add(gaps + 8)
}

/// The compact footer elements, shared by the inline and own-line layouts.
fn footer_items(
    message: &Message,
    clock: &str,
    tokens: &ThemeTokens,
    show_views: bool,
) -> Row<'static, UiMessage> {
    // Footer date colours split by direction (tdesktop msgInDateFg /
    // msgOutDateFg).
    let date_color = if standalone_sticker(message) {
        tokens.text
    } else if message.outgoing {
        tokens.msg_out_date
    } else {
        tokens.msg_in_date
    };
    let mut footer = Row::new().spacing(4).align_y(iced::Bottom);
    if message.edited {
        footer = footer.push(text("edited").size(10).color(date_color));
    }
    if show_views && message.views > 0 {
        footer = footer.push(crate::icons::icon("eye", 13)).push(
            text(compact_count(message.views))
                .size(11)
                .color(date_color),
        );
    }
    footer = footer.push(
        text(clock.to_owned())
            .size(11)
            .wrapping(Wrapping::None)
            .color(date_color),
    );
    if message.outgoing {
        footer = footer.push(text(send_mark(message.state)).size(12).color(
            if message.state == SendState::Failed {
                tokens.danger
            } else {
                tokens.link
            },
        ));
    }
    footer
}

/// Delivery mark shown after the bubble clock for outgoing messages.
const fn send_mark(state: SendState) -> &'static str {
    match state {
        SendState::Sending => "…",
        SendState::Sent => "✓",
        SendState::Read => "✓✓",
        SendState::Failed => "!",
    }
}

/// Keep the full native layout on wheel events; Iced draws only visible rows.
pub fn view(
    state: &State,
    revision: u64,
    chat_width: u32,
    scale: u16,
    poll_selection: Option<(i64, i64, Vec<i32>)>,
) -> Element<'_, UiMessage> {
    let messages = state.open_messages();
    let selected_chat = state
        .chats
        .iter()
        .find(|chat| Some(chat.id) == state.selected);
    let chat_avatar = selected_chat.and_then(|chat| chat.avatar.clone());
    let chat_kind = selected_chat.map(|chat| chat.kind);
    let sender_avatars = state.sender_avatars.clone();
    let media_candidates: Vec<_> = messages
        .iter()
        .map(|message| {
            ((message.needs_preview() || message.media_image.is_some())
                && !state.media_loads.contains_key(&message.id))
            .then_some(message.id)
        })
        .collect();
    let avatar_candidates: Vec<_> = messages
        .iter()
        .map(|message| {
            (state.settings.show_sender_avatars
                && chat_kind == Some(ChatKind::Group)
                && !message.outgoing
                && message.sender_id != message.chat_id
                && !sender_avatars.contains_key(&message.sender_id))
            .then_some(message.sender_id)
        })
        .collect();
    let selected = state.selected;
    let rows = lazy(
        (
            state.selected,
            (revision, state.preview_revision()),
            chat_width,
            scale,
            state.settings.show_views,
            state.settings.show_sender_avatars,
            state.me.as_ref().map(|me| me.name.as_str()),
            state
                .pinned_message
                .as_ref()
                .map(|m| (m.chat_id, m.id, m.text.as_str())),
            poll_selection.clone(),
        ),
        move |_| {
            build_rows(
                messages,
                FeedOptions {
                    account_name: state.me.as_ref().map(|me| me.name.as_str()),
                    pinned: state.pinned_message.as_ref(),
                    media_loads: &state.media_loads,
                    poll_selection: poll_selection.clone(),
                    chat_width,
                    scale,
                    chat_avatar: chat_avatar.clone(),
                    chat_kind,
                    sender_avatars: sender_avatars.clone(),
                    show_views: state.settings.show_views,
                    show_sender_avatars: state.settings.show_sender_avatars,
                },
            )
        },
    );
    container(
        scrollable(rows)
            .id(SCROLL_ID)
            .width(Fill)
            .height(iced::Shrink)
            .on_scroll(move |viewport| {
                // The scrollable is bottom-anchored: relative_offset 0 is the
                // newest message, 1 is the oldest. Convert once, up top.
                let progress = from_top_progress(viewport.relative_offset().y);
                let at_top = progress <= 0.02;
                let at_bottom = progress >= 0.98;
                UiMessage::FeedScrolled {
                    chat: selected,
                    message_ids: visible_media_requests(
                        &media_candidates,
                        progress,
                        viewport.bounds().height,
                    )
                    .into_iter()
                    .take(8)
                    .collect(),
                    avatar_targets: visible_media_requests(
                        &avatar_candidates,
                        progress,
                        viewport.bounds().height,
                    )
                    .into_iter()
                    .map(AvatarTarget::Sender)
                    .collect(),
                    at_top,
                    at_bottom,
                }
            })
            .anchor_bottom()
            .style(ThemeTokens::themed_scrollbar),
    )
    .align_bottom(Fill)
    .width(Fill)
    .into()
}

fn grouped_pair(first: &Message, second: &Message) -> bool {
    !first.is_service()
        && !second.is_service()
        && first.sender_id == second.sender_id
        && second.date.saturating_sub(first.date) < 300
}

fn build_rows(messages: &[Message], options: FeedOptions<'_>) -> Element<'static, UiMessage> {
    let FeedOptions {
        account_name,
        pinned,
        media_loads,
        poll_selection,
        chat_width,
        scale,
        chat_avatar,
        chat_kind,
        sender_avatars,
        show_views,
        show_sender_avatars,
    } = options;
    let tokens = ThemeTokens::default();
    let times: Vec<_> = messages
        .iter()
        .map(|message| Local.timestamp_opt(message.date, 0).single())
        .collect();
    let day = |index: usize| times[index].map(|time| time.date_naive());
    let mut feed = Column::new().width(Fill);
    let by_id: HashMap<_, _> = messages.iter().map(|m| ((m.chat_id, m.id), m)).collect();
    for (index, message) in messages.iter().enumerate() {
        let original = |id| {
            by_id
                .get(&(message.chat_id, id))
                .copied()
                .or_else(|| pinned.filter(|p| p.chat_id == message.chat_id && p.id == id))
        };
        if day(index).is_some() && (index == 0 || day(index) != day(index - 1)) {
            feed = feed.push(day_pill(messages[index].date, &tokens));
        }
        if let Some(MessageDetail::Pin { target }) = message.detail.as_deref() {
            let time = times[index]
                .map(|t| t.format("%H:%M").to_string())
                .unwrap_or_default();
            let inset = chat_kind == Some(ChatKind::Group) && show_sender_avatars;
            feed = feed.push(cards::pin(
                message,
                *target,
                original(*target),
                &time,
                inset,
                &tokens,
            ));
            continue;
        }
        if message.is_service() {
            feed = feed.push(cards::service(message, &tokens, scale));
            continue;
        }
        let same_group = |left: usize, right: usize| {
            day(left) == day(right) && grouped_pair(&messages[left], &messages[right])
        };
        let grouped = index > 0 && same_group(index - 1, index);
        let group_last = index + 1 == messages.len() || !same_group(index, index + 1);
        let mut clock = times[index]
            .map(|time| {
                if chat_kind == Some(ChatKind::Channel) {
                    // Channel posts carry the full date in their footer.
                    time.format("%b %-d at %H:%M").to_string()
                } else {
                    time.format("%H:%M").to_string()
                }
            })
            .unwrap_or_default();
        if chat_kind == Some(ChatKind::Channel)
            && footer_width(message, &clock, scale, show_views) + 26 > chat_width.saturating_sub(82)
        {
            clock = times[index]
                .map(|t| t.format("%H:%M").to_string())
                .unwrap_or_default();
        }
        let footer_w = footer_width(message, &clock, scale, show_views);
        let show_sender = chat_kind == Some(ChatKind::Group);
        let sender_width = if show_sender && !grouped && !message.outgoing {
            let name = sender_label(&message.sender_name);
            measure_text(&name, scale).saturating_add(24)
        } else {
            0
        };
        let quote = message
            .reply
            .as_ref()
            .map(|r| quote_preview(r, original(r.id), account_name));
        let reply_width = quote.as_ref().map_or(0, |q| {
            let longest = measure_text(&q.sender, 90).max(measure_text(&q.snippet, 90));
            longest + if q.image.is_some() { 76 } else { 42 }
        });
        let bubble_width = content_width(message, chat_width, scale, footer_w)
            .max(sender_width)
            .max(reply_width)
            .min(chat_width.saturating_sub(82));
        // The footer sits on the last text line when the final bubble
        // (possibly widened by sender, reply or media) has room for it.
        // Rich text keeps its own-line footer: splitting entity spans
        // across lines is not supported by the single-widget rendering.
        let has_text =
            !message.text.is_empty() && !is_media_placeholder(message.media, &message.text);
        let footer_inline = has_text
            && message.media.is_none()
            && !single_emoji(&message.text)
            && !plain_invitation(message)
            && message.detail.is_none()
            && message.rich_text.is_none()
            && message.reactions.is_empty()
            && cached_bubble_geometry(message, footer_w, chat_width, scale)
                .last_line_width
                .saturating_add(layout_core::FOOTER_GAP + footer_w)
                <= bubble_text_width(bubble_width);
        let item = bubble(
            message,
            &tokens,
            BubbleOptions {
                quote,
                media_load: media_loads.get(&message.id).copied(),
                selected: poll_selection
                    .as_ref()
                    .filter(|(chat, id, _)| *chat == message.chat_id && *id == message.id)
                    .map(|(_, _, s)| s.as_slice()),
                show_sender,
                show_avatar: show_sender && show_sender_avatars,
                grouped,
                group_last,
                scale,
                width: bubble_width,
                clock,
                footer_inline,
                show_views,
                avatar: if show_sender_avatars && chat_kind == Some(ChatKind::Group) {
                    sender_avatars.get(&message.sender_id)
                } else if message.sender_id == message.chat_id {
                    chat_avatar.as_ref()
                } else {
                    None
                },
            },
        );
        feed = feed.push(container(item).width(Fill).padding(iced::Padding {
            left: ROW_SIDE_PADDING,
            right: ROW_RIGHT_PADDING,
            bottom: if group_last { 8.0 } else { 2.0 },
            ..iced::Padding::ZERO
        }));
        if let Some(signature) = signature_label(message) {
            // Channel-post author signature under the bubble, aligned
            // with the bubble (right for own posts, avatar-inset left
            // for incoming ones).
            let label = text(format!("— {signature}")).size(11).color(tokens.muted);
            let (row, left) = if message.outgoing {
                (row![Space::new().width(Fill), label], 0.0)
            } else {
                (row![label], 12.0 + FEED_AVATAR_GUTTER + 6.0)
            };
            feed = feed.push(
                container(row.width(Fill))
                    .width(Fill)
                    .padding(iced::Padding {
                        left,
                        right: ROW_RIGHT_PADDING,
                        bottom: if grouped { 2.0 } else { 8.0 },
                        ..iced::Padding::ZERO
                    }),
            );
        }
    }
    feed.into()
}

/// Local day-separator label, matching tdesktop's `langDayOfMonthFull`.
#[must_use]
pub fn day_label(timestamp: i64) -> String {
    let now = Local::now();
    let offset = now.offset().fix().local_minus_utc();
    layout_core::format_day_separator_at(timestamp, now.timestamp(), offset)
}

fn day_pill(timestamp: i64, tokens: &ThemeTokens) -> Element<'static, UiMessage> {
    let pill = container(
        text(day_label(timestamp))
            .size(12)
            .color(tokens.text)
            .font(bold_font()),
    )
    .padding([3, 12])
    .style(ThemeTokens::badge(tokens.date_pill_bg));
    container(pill).padding([8, 0]).center_x(Fill).into()
}

/// The markup the bubble should parse: entities when present, plain text otherwise.
fn body_source(message: &Message) -> &str {
    message.rich_text.as_deref().unwrap_or(&message.text)
}

fn plain_invitation(message: &Message) -> bool {
    message.rich_text.is_none()
        && message.text.contains('?')
        && crate::proxy_link::parse(&message.text).is_some()
}

/// Render entity spans when the protocol supplied markup, plain text otherwise.
fn message_body(
    message: &Message,
    size: f32,
    width: u32,
    tokens: &ThemeTokens,
) -> Element<'static, UiMessage> {
    if plain_invitation(message) {
        let url = message.text.clone();
        return button(text("View Telegram proxy").size(size).color(tokens.link))
            .on_press(UiMessage::OpenUrl(crate::message::ProxyInput(url)))
            .style(ThemeTokens::flat_button(
                iced::Color::TRANSPARENT,
                tokens.link,
            ))
            .padding(0)
            .into();
    }
    let parsed = tg_app::text::parse(body_source(message));
    if parsed.len() == 1 && parsed[0].kind == SpanKind::Plain {
        return text(parsed[0].text.clone())
            .size(size)
            .color(tokens.text)
            .width(width)
            .into();
    }
    let spans: Vec<iced::widget::text::Span<'static, String>> = parsed
        .into_iter()
        .map(|part| {
            let base = span(part.text).size(size).color(tokens.text);
            match part.kind {
                SpanKind::Bold => base.font(bold_font()),
                SpanKind::Italic => base.font(italic_font()),
                SpanKind::Underline => base.underline(true),
                SpanKind::Strike => base.strikethrough(true),
                SpanKind::Code | SpanKind::Pre => base.font(monospace_font()),
                SpanKind::Link(url) => base.color(tokens.link).underline(true).link(url),
                SpanKind::Mention => base.color(tokens.link),
                SpanKind::Plain => base,
            }
        })
        .collect();
    rich_text(spans)
        .size(size)
        .width(width)
        .on_link_click(|url| UiMessage::OpenUrl(crate::message::ProxyInput(url)))
        .into()
}

fn bold_font() -> iced::Font {
    iced::Font {
        weight: iced::font::Weight::Bold,
        ..iced::Font::default()
    }
}

fn italic_font() -> iced::Font {
    iced::Font {
        style: iced::font::Style::Italic,
        ..iced::Font::default()
    }
}

fn monospace_font() -> iced::Font {
    iced::Font {
        family: iced::font::Family::Monospace,
        ..iced::Font::default()
    }
}

/// Plain-text body with the footer sharing the last line: lines before the
/// last keep the full inner width, the last line is followed by the footer.
fn inline_text_row(
    message: &Message,
    clock: &str,
    size: f32,
    scale: u16,
    width: u32,
    tokens: &ThemeTokens,
    show_views: bool,
) -> Element<'static, UiMessage> {
    let lines = layout_core::wrap_text(&message.text, width, |line| measure_text(line, scale));
    let mut column = Column::new().width(width);
    let (head, last) = lines.split_at(lines.len().saturating_sub(1));
    for line in head {
        column = column.push(
            text(line.clone())
                .size(size)
                .color(tokens.text)
                .width(width),
        );
    }
    let last_line = last.first().cloned().unwrap_or_default();
    let row = row![
        text(last_line).size(size).color(tokens.text).width(Fill),
        footer_items(message, clock, tokens, show_views),
    ]
    .align_y(iced::Bottom)
    .spacing(layout_core::FOOTER_GAP as f32);
    column.push(row).into()
}

/// Trimmed author signature shown under channel posts, when present.
fn signature_label(message: &Message) -> Option<String> {
    let signature = message.author_signature.trim();
    (!signature.is_empty()).then(|| signature.to_owned())
}

/// One-line label for a non-image media tile: the track/file title when
/// the message text carries one, otherwise the kind, plus the duration.
fn media_tile_label(message: &Message) -> String {
    let kind = message.media.unwrap_or(MediaKind::File);
    let title = match kind {
        MediaKind::Audio | MediaKind::File if !message.text.trim().is_empty() => {
            message.text.trim().to_owned()
        }
        _ => kind.label().to_owned(),
    };
    if message.media_duration > 0 {
        format!(
            "{title} · {}",
            tg_app::model::format_duration(message.media_duration)
        )
    } else {
        title
    }
}

fn attachment_control(
    message: &Message,
    status: Option<MediaLoad>,
) -> (&'static str, Option<UiMessage>) {
    if let Some(path) = &message.media_path {
        return if crate::links::is_openable_media_path(path) {
            ("Open", Some(UiMessage::OpenPath(path.clone())))
        } else {
            ("Downloaded", None)
        };
    }
    if message.id <= 0 {
        return ("", None);
    }
    let label = match status {
        Some(MediaLoad::Loading(_)) => return ("Downloading…", None),
        Some(MediaLoad::Failed) => "Retry download",
        None => "Download",
    };
    (
        label,
        Some(UiMessage::Action(tg_app::UserAction::DownloadAttachment {
            chat: message.chat_id,
            message_id: message.id,
        })),
    )
}

/// A download gesture never opens the resulting file.
fn media_tile(
    message: &Message,
    kind: MediaKind,
    width: u32,
    status: Option<MediaLoad>,
    tokens: &ThemeTokens,
) -> Element<'static, UiMessage> {
    let icon: Element<'static, UiMessage> = match tile_icon(kind) {
        Some(name) => crate::icons::icon(name, 21).into(),
        None => text("▶").size(18).color(tokens.text).into(),
    };
    let (state, action) = attachment_control(message, status);
    let label = media_tile_label(message);
    let content = row![
        icon,
        column![
            text(label)
                .size(12)
                .color(tokens.text)
                .wrapping(Wrapping::WordOrGlyph),
            text(state).size(10).color(tokens.muted),
        ]
        .width(Fill)
        .spacing(1),
    ]
    .spacing(8)
    .align_y(iced::alignment::Vertical::Center);
    button(content)
        .padding([8, 10])
        .width(width)
        .on_press_maybe(action)
        .style(ThemeTokens::flat_button(tokens.header_bg, tokens.text))
        .into()
}

fn tile_icon(kind: MediaKind) -> Option<&'static str> {
    match kind {
        MediaKind::File => Some("file-down"),
        MediaKind::Voice | MediaKind::Audio => Some("mic"),
        _ => None,
    }
}

fn standalone_sticker(message: &Message) -> bool {
    message.media == Some(MediaKind::Sticker)
        && (message.text.is_empty() || is_media_placeholder(message.media, &message.text))
}

fn bubble(
    message: &Message,
    tokens: &ThemeTokens,
    options: BubbleOptions<'_>,
) -> Element<'static, UiMessage> {
    let BubbleOptions {
        quote,
        media_load,
        selected,
        show_sender,
        show_avatar,
        grouped,
        group_last,
        scale,
        width,
        clock,
        avatar,
        footer_inline,
        show_views,
    } = options;
    let standalone = standalone_sticker(message);
    let background = if message.outgoing {
        tokens.out_bubble
    } else {
        tokens.in_bubble
    };
    let size = 14.0 * f32::from(scale) / 100.0;
    let text_width = bubble_text_width(width);
    let mut body = Column::new().width(text_width);
    if show_sender && !grouped && !message.outgoing {
        let sender = sender_label(&message.sender_name);
        body = body.push(
            text(sender)
                .font(iced::Font {
                    weight: iced::font::Weight::Semibold,
                    ..iced::Font::default()
                })
                .size(13)
                .color(rgb(message.sender_color))
                .width(text_width)
                .wrapping(Wrapping::None),
        );
    }
    if let (
        Some(reply),
        Some(QuotePreview {
            sender,
            snippet,
            image: thumbnail,
        }),
    ) = (&message.reply, quote)
    {
        // tdesktop paints the quote with the bubble's service/date colours, not
        // the link colour: muted on the dark incoming bubble, light on the
        // blue outgoing one.
        let (name_color, text_color) = if message.outgoing {
            (tokens.text, tokens.text)
        } else {
            (tokens.muted, tokens.muted)
        };
        let quote_color = if message.outgoing {
            tokens.link
        } else {
            tokens.accent
        };
        let inner_width = text_width.saturating_sub(if thumbnail.is_some() { 49 } else { 15 });
        let mut line = row![container(Space::new())
            .width(3)
            .height(iced::Length::Fixed(30.0))
            .style(ThemeTokens::panel(iced::Color {
                a: 0.9,
                ..quote_color
            }))];
        if let Some(raster) = thumbnail {
            line = line.push(
                image(crate::avatar::handle_plain(raster))
                    .width(30)
                    .height(30)
                    .content_fit(ContentFit::Cover),
            );
        }
        let quote = container(
            line.push(
                Column::new()
                    .spacing(0)
                    .push(
                        text(sender)
                            .size(11)
                            .color(name_color)
                            .width(inner_width)
                            .wrapping(Wrapping::None),
                    )
                    .push(
                        text(snippet)
                            .size(11)
                            .color(text_color)
                            .width(inner_width)
                            .wrapping(Wrapping::None),
                    ),
            )
            .spacing(4),
        )
        .padding([2, 4])
        .width(text_width)
        .style(move |_| iced::widget::container::Style {
            background: Some(
                iced::Color {
                    a: 0.12,
                    ..quote_color
                }
                .into(),
            ),
            border: iced::Border {
                radius: 5.0.into(),
                ..iced::Border::default()
            },
            ..iced::widget::container::Style::default()
        });
        body = if reply.id == 0 {
            body.push(quote)
        } else {
            body.push(
                mouse_area(quote).on_press(UiMessage::Action(tg_app::UserAction::JumpTo {
                    chat: message.chat_id,
                    id: reply.id,
                })),
            )
        };
    }
    if let Some(kind) = message.media {
        let (media_width, media_height) = preview_size(message, kind, text_width);
        let media: Element<'static, UiMessage> =
            if !kind.is_image() || (kind == MediaKind::Gif && message.media_image.is_none()) {
                media_tile(message, kind, text_width, media_load, tokens)
            } else if let Some(raster) = &message.media_image {
                // Image kinds render only from the decoded raster: a path
                // handle to a not-yet-valid file panics tiny-skia.
                let preview = image(crate::avatar::handle_plain(raster))
                    .width(media_width)
                    .height(media_height)
                    .content_fit(ContentFit::Contain)
                    .border_radius(8.0);
                if kind == MediaKind::Photo {
                    button(preview)
                        .padding(0)
                        .on_press(UiMessage::OpenPhoto {
                            chat: message.chat_id,
                            id: message.id,
                        })
                        .style(ThemeTokens::flat_button(background, tokens.text))
                        .into()
                } else if kind == MediaKind::Gif {
                    // Static first frame inline; the system viewer animates.
                    match &message.media_path {
                        Some(path) => button(preview)
                            .on_press(UiMessage::OpenPath(path.clone()))
                            .style(ThemeTokens::flat_button(tokens.chat_bg, tokens.text))
                            .into(),
                        None => preview.into(),
                    }
                } else {
                    preview.into()
                }
            } else if kind == MediaKind::Sticker {
                let (label, font_size) = sticker_fallback(message);
                container(
                    text(label.to_owned())
                        .size(font_size)
                        .color(tokens.text)
                        .shaping(iced::widget::text::Shaping::Advanced),
                )
                .center_x(media_width)
                .center_y(media_height)
                .into()
            } else if kind == MediaKind::Photo && message.id > 0 {
                let load = button(text(preview_label(media_load)).size(12))
                    .style(ThemeTokens::flat_button(tokens.header_bg, tokens.link))
                    .on_press_maybe(
                        (!matches!(media_load, Some(MediaLoad::Loading(_)))).then_some(
                            UiMessage::Action(tg_app::UserAction::LoadPhotoPreview {
                                chat: message.chat_id,
                                message_id: message.id,
                            }),
                        ),
                    );
                let open = button(text("Open photo").size(12))
                    .on_press(UiMessage::OpenPhoto {
                        chat: message.chat_id,
                        id: message.id,
                    })
                    .style(ThemeTokens::flat_button(tokens.header_bg, tokens.text));
                let placeholder = container(column![load, open].align_x(iced::Center).spacing(4))
                    .center_x(media_width.max(120))
                    .center_y(media_height.max(68))
                    .style(ThemeTokens::panel(tokens.header_bg));
                placeholder.into()
            } else {
                container(text(kind.label()).size(12).color(tokens.muted))
                    .center_x(media_width)
                    .center_y(media_height)
                    .style(ThemeTokens::panel(tokens.header_bg))
                    .into()
            };
        // Variable heights can put a visible photo or sticker outside the scroll estimate.
        let media = if message.needs_preview() && media_load.is_none() {
            let (chat, id) = (message.chat_id, message.id);
            iced::widget::sensor(media)
                .key((chat, id))
                .anticipate(210.0)
                .on_show(move |_| {
                    UiMessage::Action(tg_app::UserAction::RequestMedia {
                        chat,
                        message_ids: vec![id],
                    })
                })
                .into()
        } else {
            media
        };
        body = if standalone && message.outgoing {
            body.push(container(media).align_right(Fill))
        } else {
            body.push(media)
        };
    }
    // Audio and file tiles already carry the text as their title.
    let caption_in_tile = matches!(message.media, Some(MediaKind::Audio | MediaKind::File));
    let has_text = !message.text.is_empty()
        && !is_media_placeholder(message.media, &message.text)
        && !caption_in_tile;
    // A lone emoji renders at display size, like tdesktop's big emoji.
    let big_emoji = has_text && message.rich_text.is_none() && single_emoji(&message.text);
    let body_size = if big_emoji {
        (36.0 * f32::from(scale) / 100.0).max(size)
    } else {
        size
    };
    let inline =
        footer_inline && has_text && message.rich_text.is_none() && message.reactions.is_empty();
    let above = matches!(
        message.detail.as_deref(),
        Some(MessageDetail::Link { above: true, .. })
    );
    let mut card = message
        .detail
        .as_deref()
        .filter(|detail| !matches!(detail, MessageDetail::Sticker { .. }))
        .map(|detail| cards::view(message, detail, selected, tokens, size));
    if above {
        if let Some(preview) = card.take() {
            body = body.push(preview);
        }
    }
    if inline {
        body = body.push(inline_text_row(
            message, &clock, body_size, scale, text_width, tokens, show_views,
        ));
    } else if matches!(
        message.detail.as_deref(),
        Some(MessageDetail::Poll(_) | MessageDetail::Checklist { .. } | MessageDetail::Info { .. })
    ) {
        body = body.push(
            text(message.text.clone())
                .size(size)
                .font(bold_font())
                .color(tokens.text)
                .width(text_width),
        );
    } else if has_text {
        body = body.push(message_body(message, body_size, text_width, tokens));
    }
    if let Some(detail) = card {
        body = body.push(detail);
    }
    if !message.reactions.is_empty() {
        let mut chips = Row::new().spacing(3);
        for reaction in &message.reactions {
            let background = if reaction.chosen {
                tokens.accent
            } else {
                tokens.header_bg
            };
            chips = chips.push(
                button(
                    text(format!("{} {}", reaction.emoji, reaction.count))
                        .size(11)
                        .color(tokens.text),
                )
                .padding([1, 5])
                .on_press(UiMessage::Action(tg_app::UserAction::React {
                    chat: message.chat_id,
                    id: message.id,
                    emoji: reaction.emoji.clone(),
                }))
                .style(ThemeTokens::flat_button(background, tokens.text)),
            );
        }
        body = body.push(chips.wrap());
    }
    if !inline {
        // tdesktop lays the footer out right-to-left as [edited ][time][check];
        // when it did not fit on the last text line it gets its own row.
        let items = footer_items(message, &clock, tokens, show_views);
        let footer: Element<'static, UiMessage> = if standalone {
            container(items)
                .padding([2, 7])
                .style(ThemeTokens::badge(tokens.date_pill_bg))
                .into()
        } else {
            items.into()
        };
        let footer = row![Space::new().width(Fill), footer].spacing(4);
        body = body.push(footer);
    }
    let bubble_box = container(body).padding([8, 11]);
    let bubble_box = if standalone {
        bubble_box
    } else {
        bubble_box.style(ThemeTokens::bubble(
            background,
            message.outgoing,
            group_last,
        ))
    };
    // Real tinted bubble tail (port 0.4): tdesktop draws the
    // palette-tinted `bubble_tail` asset at the group's last corner;
    // the 4px radius corner underneath keeps the silhouette pointed
    // where the tail wedge overlaps the cut.
    let content: Element<'static, UiMessage> = if group_last && !standalone {
        let tail_name = if message.outgoing {
            "bubble_tail__msgout"
        } else {
            "bubble_tail_flip__msgin"
        };
        match crate::icons::td_handle(tail_name) {
            Some(handle) => {
                let tail = container(image(handle).width(6).height(10))
                    .width(Fill)
                    .height(Fill)
                    .align_x(if message.outgoing {
                        iced::alignment::Horizontal::Right
                    } else {
                        iced::alignment::Horizontal::Left
                    })
                    .align_y(iced::alignment::Vertical::Bottom);
                stack![bubble_box, tail].into()
            }
            None => bubble_box.into(),
        }
    } else {
        bubble_box.into()
    };
    let bubble = container(mouse_area(content).on_right_press(UiMessage::OpenMenu(
        ContextTarget::Message {
            chat: message.chat_id,
            id: message.id,
        },
    )))
    .width(width);
    let spacer = Space::new().width(Fill);
    let line = if message.outgoing {
        row![spacer, bubble].width(Fill)
    } else if !show_avatar {
        row![bubble, spacer].width(Fill)
    } else {
        let leading: Element<'static, UiMessage> = if group_last {
            avatar_widget(
                avatar,
                &tg_app::model::initials(&message.sender_name),
                message.sender_color,
                FEED_AVATAR_SIZE,
                tokens,
            )
        } else {
            Space::new().width(FEED_AVATAR_SIZE).into()
        };
        row![leading, bubble, spacer]
            .width(Fill)
            .spacing(6)
            .align_y(iced::alignment::Vertical::Bottom)
    };
    container(line).width(Fill).into()
}

fn avatar_widget(
    avatar: Option<&Arc<RasterImage>>,
    initials: &str,
    color: u32,
    size: u32,
    tokens: &ThemeTokens,
) -> Element<'static, UiMessage> {
    if let Some(avatar) = avatar {
        return image(crate::avatar::handle(avatar))
            .width(size)
            .height(size)
            .content_fit(ContentFit::Cover)
            .border_radius(size as f32 / 2.0)
            .into();
    }

    container(text(initials.to_owned()).size(14).color(tokens.text))
        .center(size)
        .style(ThemeTokens::avatar(rgb(color)))
        .into()
}

fn preview_label(status: Option<MediaLoad>) -> &'static str {
    match status {
        None => "Load preview",
        Some(MediaLoad::Loading(_)) => "Photo loading…",
        Some(MediaLoad::Failed) => "Retry preview",
    }
}

fn sticker_fallback(message: &Message) -> (&str, u32) {
    message
        .sticker_emoji()
        .map_or((MediaKind::Sticker.label(), 12), |emoji| (emoji, 36))
}

fn preview_size(message: &Message, kind: MediaKind, available_width: u32) -> (u32, u32) {
    if kind == MediaKind::Sticker {
        let Some(image) = &message.media_image else {
            return (64, 52);
        };
        return media_size(kind, Some((image.width, image.height)), available_width);
    }
    media_size(kind, message.media_dimensions, available_width)
}

fn media_size(kind: MediaKind, dimensions: Option<(u32, u32)>, available_width: u32) -> (u32, u32) {
    let max_width = match kind {
        MediaKind::Sticker => 220,
        MediaKind::Photo => 480,
        _ => 360,
    }
    .min(available_width.max(120));
    let (source_width, source_height) = dimensions
        .filter(|(width, height)| *width > 0 && *height > 0)
        .unwrap_or(match kind {
            MediaKind::Sticker => (220, 220),
            _ => (320, 200),
        });
    let height_limit = if kind == MediaKind::Sticker {
        220
    } else {
        MAX_MEDIA_HEIGHT
    };
    let scale = (f64::from(max_width) / f64::from(source_width))
        .min(f64::from(height_limit) / f64::from(source_height));
    (
        (f64::from(source_width) * scale).round().max(1.0) as u32,
        (f64::from(source_height) * scale).round().max(1.0) as u32,
    )
}

fn visible_media_requests(
    candidates: &[Option<i64>],
    progress_from_top: f32,
    viewport_height: f32,
) -> Vec<i64> {
    if candidates.is_empty() {
        return Vec::new();
    }
    let visible_rows = (viewport_height.max(1.0) / MEDIA_ROW_HEIGHT).ceil() as usize;
    let max_start = candidates.len().saturating_sub(visible_rows);
    let progress = if progress_from_top.is_finite() {
        progress_from_top.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let start = (progress * max_start as f32).round() as usize;
    let start = start.saturating_sub(MEDIA_OVERSCAN_ROWS);
    let end = (start + visible_rows + MEDIA_OVERSCAN_ROWS * 2).min(candidates.len());
    candidates[start..end]
        .iter()
        .flatten()
        .copied()
        .take(32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_reactions_and_tall_photos_reserve_the_footer_without_wide_gaps() {
        let mut row = sample_message();
        row.text = "ok".into();
        row.outgoing = true;
        row.reactions.push(tg_app::model::Reaction {
            emoji: "❤️".into(),
            count: 1,
            chosen: false,
        });
        let width = content_width(&row, 700, 100, 60);
        assert!((82..130).contains(&width));
        row.media = Some(MediaKind::Photo);
        row.media_dimensions = Some((200, 1000));
        row.text = "Caption with many words ".repeat(8);
        assert!((106..=165).contains(&content_width(&row, 700, 100, 60)));
        assert!(content_width(&row, 700, 100, 190) >= 212);
        row.media_dimensions = Some((1000, 200));
        assert!(content_width(&row, 700, 100, 60) > 400);
        row.media = None;
        row.text.clear();
        assert!(content_width(&row, 320, 85, 198) >= 220);
        assert_eq!(
            footer_width(&row, "12:34", 85, true),
            footer_width(&row, "12:34", 100, true)
        );
    }

    #[test]
    fn plain_proxy_invitation_is_clickable_without_entities() {
        let mut row = sample_message();
        row.text = "tg://socks?server=example.org&port=80".into();
        assert!(plain_invitation(&row));
        row.rich_text = Some(format!("`{}`", row.text));
        assert!(!plain_invitation(&row));
        row.rich_text = None;
        row.text = "see https://t.me/socks?server=example.org&port=80".into();
        assert!(!plain_invitation(&row));
    }

    #[test]
    fn reply_uses_loaded_original_and_preserves_partial_quotes() {
        let mut original = sample_message();
        original.outgoing = true;
        original.sender_name = "Me".into();
        original.media = Some(MediaKind::Photo);
        original.text = "Full caption".into();
        let reply = tg_app::model::Reply {
            id: original.id,
            sender: "Message".into(),
            snippet: "Original message".into(),
        };
        let quote = quote_preview(&reply, Some(&original), Some("Taylor"));
        assert_eq!(
            (quote.sender.as_str(), quote.snippet.as_str()),
            ("Taylor", "Full caption")
        );
        assert!(quote.image.is_none());
        original.media_image = Some(Arc::new(RasterImage {
            width: 1,
            height: 1,
            rgba: Arc::from([1, 2, 3, 255]),
        }));
        let partial = tg_app::model::Reply {
            snippet: "caption".into(),
            ..reply
        };
        let quote = quote_preview(&partial, Some(&original), Some("Taylor"));
        assert_eq!(quote.snippet, "caption");
        assert!(Arc::ptr_eq(
            quote.image.unwrap(),
            original.media_image.as_ref().unwrap()
        ));
        original.outgoing = false;
        assert_eq!(
            quote_preview(&partial, Some(&original), Some("Taylor")).sender,
            "Me"
        );
    }

    #[test]
    fn document_tile_does_not_offer_playback_for_plugins() {
        assert_eq!(tile_icon(MediaKind::File), Some("file-down"));
        let mut row = sample_message();
        row.media = Some(MediaKind::File);
        row.media_path = Some("sample.plugin".into());
        assert!(matches!(
            attachment_control(&row, None),
            ("Downloaded", None)
        ));
    }

    #[test]
    fn attachment_tiles_require_a_click_and_keep_the_opener_allowlist() {
        let mut row = sample_message();
        row.id = 7;
        row.media = Some(MediaKind::File);
        assert!(matches!(
            attachment_control(&row, None),
            (
                "Download",
                Some(UiMessage::Action(tg_app::UserAction::DownloadAttachment {
                    message_id: 7,
                    ..
                }))
            )
        ));
        assert!(
            attachment_control(&row, Some(MediaLoad::Loading(std::time::Instant::now())))
                .1
                .is_none()
        );
        row.media_path = Some("setup.msi".into());
        assert!(attachment_control(&row, None).1.is_none());
        row.media_path = Some("example.pdf".into());
        assert!(matches!(
            attachment_control(&row, None).1,
            Some(UiMessage::OpenPath(_))
        ));
    }

    #[test]
    fn photo_progress_requires_an_active_request() {
        assert_eq!(preview_label(None), "Load preview");
        assert_eq!(preview_label(Some(MediaLoad::Failed)), "Retry preview");
        assert_eq!(
            preview_label(Some(MediaLoad::Loading(std::time::Instant::now()))),
            "Photo loading…"
        );
    }

    #[test]
    fn visible_requests_follow_the_scroll_from_the_top() {
        let candidates: Vec<Option<i64>> = (0..100).map(Some).collect();
        let top = visible_media_requests(&candidates, 0.0, 100.0);
        let bottom = visible_media_requests(&candidates, 1.0, 100.0);
        assert!(top.iter().all(|id| *id < 20));
        assert!(bottom.iter().all(|id| *id > 80));
        assert!(visible_media_requests(&candidates, f32::NAN, 100.0)
            .iter()
            .all(|id| *id < 20));
    }

    #[test]
    fn entity_markup_wins_over_plain_text() {
        let mut message = sample_message();
        message.text = "bold text".into();
        message.rich_text = Some("**bold** text".into());
        assert_eq!(body_source(&message), "**bold** text");
        message.rich_text = None;
        assert_eq!(body_source(&message), "bold text");
    }

    #[test]
    fn formatted_markup_builds_a_bubble_without_panicking() {
        let tokens = ThemeTokens::default();
        let mut message = sample_message();
        message.text = "**bold** `code` [link](https://example.com) @ada".into();
        let markup = message.text.clone();
        message.rich_text = Some(markup);
        let _ = message_body(&message, 14.0, 300, &tokens);
        message.rich_text = None;
        let _ = message_body(&message, 14.0, 300, &tokens);
    }

    fn sample_message() -> Message {
        Message {
            id: 1,
            chat_id: 10,
            sender_id: 2,
            sender_name: "Ada".into(),
            sender_color: 0x52_88_c1,
            text: "hello".into(),
            rich_text: None,
            detail: None,
            date: 0,
            outgoing: false,
            state: SendState::Sent,
            reply: None,
            media: None,
            media_dimensions: None,
            media_path: None,
            media_image: None,
            edited: false,
            random_id: 0,
            views: 0,
            media_duration: 0,
            author_signature: String::new(),
            reactions: Vec::new(),
        }
    }

    #[test]
    fn bubble_text_uses_the_inner_width_for_wrapping() {
        assert_eq!(bubble_text_width(120), 98);
        assert_eq!(bubble_text_width(430), 408);
    }

    #[test]
    fn height_offset_weights_tall_rows() {
        // Uniform heights degenerate to the old index fraction.
        assert!((height_relative_offset(&[10.0, 10.0, 10.0], 2) - 0.0).abs() < f32::EPSILON);
        assert!((height_relative_offset(&[10.0, 10.0, 10.0], 0) - 2.0 / 3.0).abs() < 1e-6);
        // A tall row below pulls the offset down vs. counting rows.
        let offset = height_relative_offset(&[10.0, 10.0, 100.0], 1);
        assert!((offset - 100.0 / 120.0).abs() < 1e-6, "got {offset}");
        assert_eq!(height_relative_offset(&[], 0), 0.0);
        assert_eq!(height_relative_offset(&[0.0, 0.0], 0), 0.0);
    }

    #[test]
    fn service_rows_break_groups_and_link_cards_reserve_space() {
        let mut row = sample_message();
        let plain = estimate_row_heights(&[row.clone(), row.clone()], 600, 100);
        let mut event = row.clone();
        event.detail = Some(Arc::new(MessageDetail::Service));
        let separated = estimate_row_heights(&[event, row.clone()], 600, 100);
        assert!(separated[1] > plain[1]);
        row.detail = Some(Arc::new(MessageDetail::Link {
            site: "Site".into(),
            title: "Title".into(),
            description: "Details".into(),
            url: "https://example.org".into(),
            above: false,
        }));
        let preview = cards::view(
            &row,
            row.detail.as_deref().unwrap(),
            None,
            &ThemeTokens::default(),
            14.,
        );
        assert_eq!(
            preview.as_widget().size().height,
            iced::Shrink,
            "a scrollable gives fill-height cards no intrinsic space"
        );
        assert!(estimate_row_heights(&[row], 600, 100)[0] > plain[0]);
    }

    #[test]
    fn estimated_heights_grow_with_text_media_and_day_breaks() {
        let mut short = sample_message();
        short.id = 1;
        short.date = 1_700_000_000;
        let mut long = short.clone();
        long.id = 2;
        long.date = 1_700_000_100;
        long.text = "word ".repeat(120);
        let mut media = short.clone();
        media.id = 3;
        media.date = 1_700_000_200;
        media.media = Some(MediaKind::Photo);
        media.media_dimensions = Some((800, 600));
        media.text = "[Media]".into();
        let mut next_day = short.clone();
        next_day.id = 4;
        next_day.date = 1_700_000_000 + 90_000;
        next_day.sender_id = 9;

        let mut grouped_after = next_day.clone();
        grouped_after.id = 5;
        grouped_after.date = next_day.date + 100;

        let heights =
            estimate_row_heights(&[short, long, media, next_day, grouped_after], 700, 100);
        assert_eq!(heights.len(), 5);
        assert!(heights[1] > heights[0], "long text is taller: {heights:?}");
        assert!(
            heights[2] > heights[0],
            "media row dwarfs a text row: {heights:?}"
        );
        assert!(
            heights[3] > heights[4] + 20.0,
            "day pill + sender label on the first row of a day: {heights:?}"
        );
    }

    #[test]
    fn cached_bubble_width_matches_the_uncached_result() {
        let mut message = sample_message();
        message.text = "hello world".into();
        let first = cached_bubble_geometry(&message, 0, 700, 100);
        assert_eq!(cached_bubble_geometry(&message, 0, 700, 100), first);

        message.text = "word ".repeat(60);
        let uncached =
            layout_core::bubble_geometry(&message.text, 700, 0, |s| measure_text(s, 100));
        assert_eq!(cached_bubble_geometry(&message, 0, 700, 100), uncached);
        assert!(width_cache_len() >= 1, "inserted geometries are counted");
    }

    #[test]
    fn bubble_width_shrinks_to_text() {
        let short = bubble_width_for("hi", 700, 100);
        let long = bubble_width_for(&"word ".repeat(60), 700, 100);
        assert!(short < long);
        assert!(long <= 430);
        assert!(short >= 160);
    }

    #[test]
    fn sender_names_are_capped_to_a_single_line_label() {
        let label = sender_label("Ku$Tarnik_FI #PEAK with a very long username");

        assert!(label.chars().count() <= SENDER_LABEL_CHARS);
        assert!(label.ends_with('…'));
    }

    #[test]
    fn sticker_fallback_uses_a_compact_label_for_missing_emoji() {
        let mut row = sample_message();
        row.media = Some(MediaKind::Sticker);
        for (emoji, expected) in [("🐈‍⬛", "🐈‍⬛"), ("  ", "Sticker")] {
            row.detail = Some(Arc::new(MessageDetail::Sticker {
                emoji: emoji.into(),
                preview: tg_app::model::StickerPreview::Missing,
            }));
            assert_eq!(sticker_fallback(&row).0, expected);
        }
    }

    #[test]
    fn sticker_without_metadata_uses_the_decoded_aspect_ratio_in_both_directions() {
        let mut row = sample_message();
        row.text = "🐱".into();
        assert!(!standalone_sticker(&row));
        row.media = Some(MediaKind::Sticker);
        assert!(!standalone_sticker(&row));
        row.media_dimensions = None;
        row.text.clear();
        assert!(standalone_sticker(&row));
        for outgoing in [false, true] {
            row.outgoing = outgoing;
            for (width, height, expected) in [(1, 2, (110, 220)), (2, 1, (220, 110))] {
                row.media_image = Some(Arc::new(RasterImage {
                    width,
                    height,
                    rgba: Arc::from([0, 0, 0, 0, 1, 2, 3, 255]),
                }));
                assert_eq!(preview_size(&row, MediaKind::Sticker, 400), expected);
            }
        }
    }

    #[test]
    fn sticker_fallback_occupies_less_space_than_a_square_preview() {
        let mut row = sample_message();
        row.text.clear();
        row.media = Some(MediaKind::Sticker);
        row.media_dimensions = Some((512, 512));
        let fallback = estimate_row_heights(std::slice::from_ref(&row), 700, 100)[0];
        row.media_image = Some(Arc::new(RasterImage {
            width: 1,
            height: 1,
            rgba: Arc::from([1, 2, 3, 255]),
        }));
        let decoded = estimate_row_heights(&[row], 700, 100)[0];
        assert!(decoded > fallback);
    }

    #[test]
    fn media_preview_fits_the_feed_without_changing_aspect_ratio() {
        assert_eq!(
            media_size(MediaKind::Photo, Some((1_600, 900)), 700),
            (480, 270)
        );
        assert_eq!(
            media_size(MediaKind::Sticker, Some((512, 512)), 700),
            (220, 220)
        );
        assert_eq!(
            media_size(MediaKind::Photo, Some((1_200, 800)), 240),
            (240, 160)
        );
    }

    #[test]
    fn every_send_state_has_a_distinct_mark() {
        assert_eq!(
            [
                send_mark(SendState::Sending),
                send_mark(SendState::Sent),
                send_mark(SendState::Read),
                send_mark(SendState::Failed),
            ],
            ["…", "✓", "✓✓", "!"]
        );
    }

    #[test]
    fn media_placeholders_are_not_rendered_as_captions() {
        assert!(is_media_placeholder(Some(MediaKind::Photo), "[Media]"));
        assert!(is_media_placeholder(Some(MediaKind::Sticker), "[Sticker]"));
        assert!(!is_media_placeholder(
            Some(MediaKind::Photo),
            "photo caption"
        ));
        assert!(!is_media_placeholder(None, "[Media]"));
    }

    #[test]
    fn bottom_anchored_offset_converts_to_top_progress() {
        // Iced reports 0 at the newest message and 1 at the oldest.
        assert_eq!(from_top_progress(0.0), 1.0);
        assert_eq!(from_top_progress(1.0), 0.0);
        assert_eq!(from_top_progress(0.25), 0.75);
        // Empty/degenerate extents must never read as the top.
        assert_eq!(from_top_progress(f32::NAN), 1.0);
        assert_eq!(from_top_progress(f32::INFINITY), 1.0);
    }

    #[test]
    fn view_counts_use_compact_tdesktop_notation() {
        assert_eq!(compact_count(0), "0");
        assert_eq!(compact_count(999), "999");
        assert_eq!(compact_count(1_000), "1K");
        assert_eq!(compact_count(69_000), "69K");
        assert_eq!(compact_count(1_234), "1.2K");
        assert_eq!(compact_count(1_000_000), "1M");
        assert_eq!(compact_count(2_540_000), "2.5M");
    }

    #[test]
    fn visible_media_window_tracks_the_scrolled_message_region() {
        let candidates: Vec<_> = (0..100)
            .map(|index| (index % 10 == 0).then_some(index))
            .collect();
        let top = visible_media_requests(&candidates, 0.0, 160.0);
        let bottom = visible_media_requests(&candidates, 1.0, 160.0);

        assert!(top.contains(&0));
        assert!(!top.contains(&90));
        assert!(bottom.contains(&90));
        assert!(!bottom.contains(&0));
    }

    #[test]
    fn single_emoji_detection_covers_sequences_and_rejects_text() {
        assert!(single_emoji("😀"));
        assert!(single_emoji(" ❤️ "));
        assert!(single_emoji("✌️"));
        assert!(single_emoji("👨‍👩‍👧‍👦"));
        assert!(single_emoji("👍🏽"));
        assert!(!single_emoji("😀😀"));
        assert!(!single_emoji("hi 😀"));
        assert!(!single_emoji("a"));
        assert!(!single_emoji(""));
        assert!(!single_emoji("123"));
    }

    #[test]
    fn footer_width_grows_with_views_and_the_outgoing_mark() {
        let mut message = sample_message();
        let plain = footer_width(&message, "12:34", 100, true);
        message.views = 69_000;
        let with_views = footer_width(&message, "12:34", 100, true);
        assert!(with_views > plain);
        message.outgoing = true;
        let outgoing = footer_width(&message, "12:34", 100, true);
        assert!(outgoing > with_views);
        message.edited = true;
        assert!(footer_width(&message, "12:34", 100, true) > outgoing);
        // Hidden view counters take no space in the footer.
        let mut hidden_views = sample_message();
        hidden_views.views = 69_000;
        assert_eq!(
            footer_width(&hidden_views, "12:34", 100, false),
            footer_width(&sample_message(), "12:34", 100, false)
        );
    }

    #[test]
    fn signature_label_is_the_trimmed_author_signature() {
        let mut message = sample_message();
        assert_eq!(signature_label(&message), None);
        message.author_signature = "  Alice (admin) ".into();
        assert_eq!(signature_label(&message), Some("Alice (admin)".into()));
        message.author_signature = "   ".into();
        assert_eq!(signature_label(&message), None);
    }

    #[test]
    fn media_tiles_label_the_kind_and_duration() {
        let mut voice = sample_message();
        voice.media = Some(MediaKind::Voice);
        voice.media_duration = 42;
        assert_eq!(media_tile_label(&voice), "Voice message · 0:42");

        let mut audio = sample_message();
        audio.media = Some(MediaKind::Audio);
        audio.media_duration = 180;
        audio.text = "Song — Band".into();
        assert_eq!(media_tile_label(&audio), "Song — Band · 3:00");

        let mut doc = sample_message();
        doc.media = Some(MediaKind::File);
        doc.text = "report.pdf".into();
        assert_eq!(media_tile_label(&doc), "report.pdf");

        let mut video = sample_message();
        video.media = Some(MediaKind::Video);
        assert_eq!(media_tile_label(&video), "Video");
    }

    #[test]
    fn bubbles_build_with_an_inline_footer_for_plain_and_rich_text() {
        let tokens = ThemeTokens::default();
        for rich_text in [None, Some("**bold** hi".into())] {
            let mut message = sample_message();
            message.text = "a fairly long plain message that wraps onto a second line here".into();
            message.rich_text = rich_text;
            let options = BubbleOptions {
                quote: None,
                media_load: None,
                selected: None,
                show_sender: true,
                show_avatar: true,
                grouped: false,
                group_last: true,
                scale: 100,
                width: 300,
                clock: "12:34".into(),
                avatar: None,
                footer_inline: true,
                show_views: true,
            };
            let _ = bubble(&message, &tokens, options);
        }
    }

    #[test]
    fn day_labels_are_local_and_never_epoch() {
        let now = Local::now();
        let label = day_label(now.timestamp());
        assert!(
            label.contains(&now.format("%B").to_string()),
            "expected a month name, got {label:?}"
        );
        assert!(!label.contains("Today"));
        // The epoch is a far date, so its year is shown and no DD.MM.YY leaks.
        assert_eq!(day_label(0), "January 1, 1970");
    }
}
