//! Chat feed with stable, renderer-measured scroll geometry.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::Arc;

use chrono::{Local, Offset as _, TimeZone as _};
use iced::widget::text::Wrapping;
use iced::widget::{
    button, column, container, image, lazy, mouse_area, operation, rich_text, row, scrollable,
    span, text, Column, Row, Space,
};
use iced::{ContentFit, Element, Fill, Task};
use tg_app::model::{AvatarTarget, ChatKind, MediaKind, Message, RasterImage, SendState};
use tg_app::state::State;
use tg_app::text::SpanKind;

use crate::message::{ContextTarget, Message as UiMessage};
use crate::theme::{rgb, ThemeTokens};

const SCROLL_ID: &str = "chat-history";
const FEED_AVATAR_SIZE: u32 = 34;
const FEED_AVATAR_GUTTER: f32 = 40.0;
const MEDIA_ROW_HEIGHT: f32 = 80.0;
const MEDIA_OVERSCAN_ROWS: usize = 8;
const MAX_MEDIA_HEIGHT: u32 = 420;
const SENDER_LABEL_CHARS: usize = 16;

fn sender_label(name: &str) -> String {
    crate::sidebar::ellipsis(name, SENDER_LABEL_CHARS)
}

struct FeedOptions {
    chat_width: u32,
    scale: u16,
    chat_avatar: Option<Arc<RasterImage>>,
    chat_kind: Option<ChatKind>,
    sender_avatars: Arc<HashMap<i64, Arc<RasterImage>>>,
    menu_target: Option<ContextTarget>,
    pending_delete: Option<(i64, i64)>,
}

struct BubbleOptions<'a> {
    grouped: bool,
    group_last: bool,
    scale: u16,
    width: u32,
    clock: String,
    avatar: Option<&'a Arc<RasterImage>>,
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
/// Row heights are renderer-measured, so the exact pixel offset is unknown to
/// the application. The relative offset is a close approximation that puts the
/// target near the viewport for the common "reply a few rows up" case; a page
/// loaded around the target places it exactly at the bottom.
pub(crate) fn scroll_to_message(state: &State, message_id: i64) -> Task<UiMessage> {
    let messages = state.open_messages();
    let Some(index) = messages.iter().position(|message| message.id == message_id) else {
        return Task::none();
    };
    let last = messages.len().saturating_sub(1);
    // `anchor_bottom` measures the offset from the bottom edge: 0 is newest.
    let relative = if last == 0 {
        0.0
    } else {
        (last - index) as f32 / last as f32
    };
    operation::snap_to(
        SCROLL_ID,
        operation::RelativeOffset {
            x: None,
            y: Some(relative.clamp(0.0, 1.0)),
        },
    )
}

/// Approximate rendered width for the bubble's shrink-to-fit calculation.
///
/// Uses the shared Unicode-aware estimate at the bubble's 14 px base size
/// scaled by the user's font percentage.
pub fn measure_text(text: &str, scale: u16) -> u32 {
    let font_size = (14u32.saturating_mul(u32::from(scale)) / 100).max(1);
    layout_core::text_width(text, u16::try_from(font_size).unwrap_or(u16::MAX))
}

/// Shrink-to-fit bubble width, constrained by the available chat width.
pub fn bubble_width_for(text: &str, chat_width: u32, scale: u16) -> u32 {
    layout_core::bubble_width(text, chat_width, |s| measure_text(s, scale))
}

/// Upper bound on memoized bubble widths, cleared wholesale when exceeded.
const WIDTH_CACHE_CAP: usize = 4_096;

thread_local! {
    static WIDTH_CACHE: RefCell<HashMap<(i64, u64, u32, u16), u32>> =
        RefCell::new(HashMap::new());
}

/// Memoized [`bubble_width_for`] keyed by message content and layout inputs.
///
/// A rebuild after one new message would otherwise re-wrap the whole open
/// history; unchanged rows now reuse their width.
fn cached_bubble_width(message: &Message, chat_width: u32, scale: u16) -> u32 {
    let mut hasher = DefaultHasher::new();
    message.text.hash(&mut hasher);
    message.rich_text.hash(&mut hasher);
    let key = (message.id, hasher.finish(), chat_width, scale);
    WIDTH_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(width) = cache.get(&key) {
            return *width;
        }
        if cache.len() >= WIDTH_CACHE_CAP {
            cache.clear();
        }
        let width = bubble_width_for(&message.text, chat_width, scale);
        cache.insert(key, width);
        width
    })
}

fn bubble_text_width(width: u32) -> u32 {
    width.saturating_sub(22)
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

/// Delivery mark shown after the bubble clock for outgoing messages.
fn send_mark(state: SendState) -> &'static str {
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
    menu_target: Option<ContextTarget>,
    pending_delete: Option<(i64, i64)>,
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
            (message.id > 0 && message.media.is_some() && message.media_path.is_none())
                .then_some(message.id)
        })
        .collect();
    let avatar_candidates: Vec<_> = messages
        .iter()
        .map(|message| {
            (chat_kind == Some(ChatKind::Group)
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
            revision,
            chat_width,
            scale,
            menu_target,
            pending_delete,
        ),
        move |_| {
            build_rows(
                messages,
                FeedOptions {
                    chat_width,
                    scale,
                    chat_avatar: chat_avatar.clone(),
                    chat_kind,
                    sender_avatars: sender_avatars.clone(),
                    menu_target,
                    pending_delete,
                },
            )
        },
    );
    scrollable(rows)
        .id(SCROLL_ID)
        .width(Fill)
        .height(Fill)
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
                ),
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
        .style(ThemeTokens::themed_scrollbar)
        .into()
}

fn build_rows(messages: &[Message], options: FeedOptions) -> Element<'static, UiMessage> {
    let FeedOptions {
        chat_width,
        scale,
        chat_avatar,
        chat_kind,
        sender_avatars,
        menu_target,
        pending_delete,
    } = options;
    let tokens = ThemeTokens::default();
    let times: Vec<_> = messages
        .iter()
        .map(|message| Local.timestamp_opt(message.date, 0).single())
        .collect();
    let day = |index: usize| times[index].map(|time| time.date_naive());
    let mut feed = Column::new().width(Fill);
    for (index, message) in messages.iter().enumerate() {
        if day(index).is_some() && (index == 0 || day(index) != day(index - 1)) {
            feed = feed.push(day_pill(messages[index].date, &tokens));
        }
        let same_group = |left: usize, right: usize| {
            messages[left].sender_id == messages[right].sender_id
                && day(left) == day(right)
                && messages[right].date.saturating_sub(messages[left].date) < 300
        };
        let grouped = index > 0 && same_group(index - 1, index);
        let group_last = index + 1 == messages.len() || !same_group(index, index + 1);
        let clock = times[index]
            .map(|time| {
                if chat_kind == Some(ChatKind::Channel) {
                    // Channel posts carry the full date in their footer.
                    time.format("%b %-d at %H:%M").to_string()
                } else {
                    time.format("%H:%M").to_string()
                }
            })
            .unwrap_or_default();
        let text_width = cached_bubble_width(message, chat_width, scale);
        let sender_width = if !grouped && !message.outgoing {
            let name = sender_label(&message.sender_name);
            measure_text(&name, scale).saturating_add(24)
        } else {
            0
        };
        let reply_width = message
            .reply
            .as_ref()
            .map(|reply| {
                let sender = sender_label(&reply.sender);
                let snippet = crate::sidebar::ellipsis(&reply.snippet, 48);
                bubble_width_for(&format!("↩ {sender}: {snippet}"), chat_width, scale)
            })
            .unwrap_or_default();
        let media_width = message
            .media
            .map(|kind| {
                media_size(
                    kind,
                    message.media_dimensions,
                    chat_width.saturating_sub(60).max(120),
                )
                .0 + 24
            })
            .unwrap_or_default();
        let item = bubble(
            message,
            &tokens,
            BubbleOptions {
                grouped,
                group_last,
                scale,
                width: text_width
                    .max(media_width)
                    .max(sender_width)
                    .max(reply_width),
                clock,
                avatar: if chat_kind == Some(ChatKind::Group) {
                    sender_avatars.get(&message.sender_id)
                } else if message.sender_id == message.chat_id {
                    chat_avatar.as_ref()
                } else {
                    None
                },
            },
        );
        let item: Element<'static, UiMessage> =
            if crate::message_menu::matches(menu_target, message) {
                column![
                    item,
                    crate::message_menu::view(
                        message,
                        &tokens,
                        pending_delete == Some((message.chat_id, message.id)),
                        FEED_AVATAR_GUTTER,
                    )
                ]
                .width(Fill)
                .spacing(2)
                .into()
            } else {
                item
            };
        feed = feed.push(container(item).width(Fill).padding(iced::Padding {
            left: 12.0,
            right: 12.0,
            bottom: if grouped { 2.0 } else { 8.0 },
            ..iced::Padding::ZERO
        }));
    }
    feed.into()
}

/// Local day-separator label, matching tdesktop's `langDayOfMonthFull`.
pub fn day_label(timestamp: i64) -> String {
    let now = Local::now();
    let offset = now.offset().fix().local_minus_utc();
    layout_core::format_day_separator_at(timestamp, now.timestamp(), offset)
}

fn day_pill(timestamp: i64, tokens: &ThemeTokens) -> Element<'static, UiMessage> {
    container(text(day_label(timestamp)).size(11).color(tokens.text))
        .center_x(Fill)
        .style(ThemeTokens::panel(tokens.header_bg))
        .padding(3)
        .into()
}

/// The markup the bubble should parse: entities when present, plain text otherwise.
fn body_source(message: &Message) -> &str {
    message.rich_text.as_deref().unwrap_or(&message.text)
}

/// Render entity spans when the protocol supplied markup, plain text otherwise.
fn message_body(
    message: &Message,
    size: f32,
    width: u32,
    tokens: &ThemeTokens,
) -> Element<'static, UiMessage> {
    let parsed = tg_app::text::parse(body_source(message));
    if parsed.len() == 1 && parsed[0].kind == SpanKind::Plain {
        return text(parsed[0].text.clone())
            .size(size)
            .color(tokens.text)
            .width(iced::Length::Fixed(width as f32))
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
        .width(iced::Length::Fixed(width as f32))
        .on_link_click(UiMessage::OpenUrl)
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

fn bubble(
    message: &Message,
    tokens: &ThemeTokens,
    options: BubbleOptions<'_>,
) -> Element<'static, UiMessage> {
    let BubbleOptions {
        grouped,
        group_last,
        scale,
        width,
        clock,
        avatar,
    } = options;
    let background = if message.outgoing {
        tokens.out_bubble
    } else {
        tokens.in_bubble
    };
    let size = 14.0 * f32::from(scale) / 100.0;
    let text_width = bubble_text_width(width);
    let mut body = Column::new().width(iced::Length::Fixed(text_width as f32));
    if !grouped && !message.outgoing {
        let sender = sender_label(&message.sender_name);
        body = body.push(
            text(sender)
                .size(11)
                .color(rgb(message.sender_color))
                .width(iced::Length::Fixed(text_width as f32))
                .wrapping(Wrapping::None),
        );
    }
    if let Some(reply) = &message.reply {
        let sender = sender_label(&reply.sender);
        let snippet = crate::sidebar::ellipsis(&reply.snippet, 48);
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
        let inner_width = text_width.saturating_sub(15);
        let quote = container(
            row![
                container(Space::new())
                    .width(3)
                    .height(iced::Length::Fixed(30.0))
                    .style(ThemeTokens::panel(iced::Color {
                        a: 0.9,
                        ..quote_color
                    })),
                Column::new()
                    .spacing(0)
                    .push(
                        text(format!("↩ {sender}"))
                            .size(11)
                            .color(name_color)
                            .width(iced::Length::Fixed(inner_width as f32))
                            .wrapping(Wrapping::None)
                    )
                    .push(
                        text(snippet)
                            .size(11)
                            .color(text_color)
                            .width(iced::Length::Fixed(inner_width as f32))
                            .wrapping(Wrapping::None)
                    ),
            ]
            .spacing(4),
        )
        .padding([2, 4])
        .width(iced::Length::Fixed(text_width as f32))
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
        body = body.push(mouse_area(quote).on_press(UiMessage::Action(
            tg_app::UserAction::JumpTo {
                chat: message.chat_id,
                id: reply.id,
            },
        )));
    }
    if let Some(kind) = message.media {
        let (media_width, media_height) = media_size(kind, message.media_dimensions, text_width);
        let media: Element<'static, UiMessage> = if let Some(path) = &message.media_path {
            let preview = image(image::Handle::from_path(path.clone()))
                .width(media_width)
                .height(media_height)
                .content_fit(ContentFit::Contain)
                .border_radius(8.0);
            if kind == MediaKind::Photo {
                button(preview)
                    .on_press(UiMessage::OpenPhoto {
                        chat: message.chat_id,
                        id: message.id,
                    })
                    .style(ThemeTokens::flat_button(tokens.chat_bg, tokens.text))
                    .into()
            } else {
                preview.into()
            }
        } else {
            let placeholder = container(
                text(format!("{} loading…", kind.label()))
                    .size(12)
                    .color(tokens.muted),
            )
            .width(media_width)
            .height(media_height)
            .center_x(Fill)
            .center_y(Fill)
            .style(ThemeTokens::panel(tokens.header_bg));
            if kind == MediaKind::Photo {
                button(placeholder)
                    .on_press(UiMessage::OpenPhoto {
                        chat: message.chat_id,
                        id: message.id,
                    })
                    .style(ThemeTokens::flat_button(tokens.chat_bg, tokens.text))
                    .into()
            } else {
                placeholder.into()
            }
        };
        body = body.push(media);
    }
    if !message.text.is_empty() && !is_media_placeholder(message.media, &message.text) {
        body = body.push(message_body(message, size, text_width, tokens));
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
    // tdesktop lays the footer out right-to-left as [edited ][time][check].
    let mut footer = row![Space::new().width(Fill)].spacing(4);
    if message.edited {
        footer = footer.push(text("edited").size(10).color(tokens.muted));
    }
    if message.views > 0 {
        footer = footer.push(
            text(format!("👁 {}", compact_count(message.views)))
                .size(11)
                .color(tokens.muted),
        );
    }
    footer = footer.push(text(clock).size(11).color(tokens.muted));
    if message.outgoing {
        footer = footer.push(text(send_mark(message.state)).size(11).color(tokens.link));
    }
    body = body.push(footer);
    let content = container(body)
        .padding([8, 11])
        .style(ThemeTokens::bubble(background, group_last));
    let bubble = container(mouse_area(content).on_press(UiMessage::OpenMenu(
        ContextTarget::Message {
            chat: message.chat_id,
            id: message.id,
        },
    )))
    .width(iced::Length::Fixed(width as f32));
    let spacer = Space::new().width(Fill);
    let line = if message.outgoing {
        row![spacer, bubble].width(Fill)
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
    let scale = (f64::from(max_width) / f64::from(source_width))
        .min(f64::from(MAX_MEDIA_HEIGHT) / f64::from(source_height));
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
            sender_color: 0x5288c1,
            text: "hello".into(),
            rich_text: None,
            date: 0,
            outgoing: false,
            state: SendState::Sent,
            reply: None,
            media: None,
            media_dimensions: None,
            media_path: None,
            edited: false,
            random_id: 0,
            views: 0,
            reactions: Vec::new(),
        }
    }

    #[test]
    fn bubble_text_uses_the_inner_width_for_wrapping() {
        assert_eq!(bubble_text_width(120), 98);
        assert_eq!(bubble_text_width(430), 408);
    }

    #[test]
    fn cached_bubble_width_matches_the_uncached_result() {
        let mut message = sample_message();
        message.text = "hello world".into();
        let first = cached_bubble_width(&message, 700, 100);
        assert_eq!(cached_bubble_width(&message, 700, 100), first);
        assert_eq!(first, bubble_width_for(&message.text, 700, 100));

        message.text = "word ".repeat(60);
        assert_eq!(
            cached_bubble_width(&message, 700, 100),
            bubble_width_for(&message.text, 700, 100)
        );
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
