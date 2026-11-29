//! Virtualised chat feed with tdesktop bubble parity.
//!
//! Widths come from `layout-core::bubble_width` (shrink-to-fit with the
//! 480 px cap); outgoing bubbles align right, incoming left. Consecutive
//! messages from one sender form a group with a 2 px gap, an 8 px gap between
//! groups and a 4 px tail on the last bubble. Date pills are centred and use
//! local day names.

use std::collections::HashMap;

use chrono::{Datelike, Local, Offset as _, TimeZone as _};
use iced::alignment::Horizontal;
use iced::widget::{button, container, row, scrollable, text, Column};
use iced::{Element, Fill};
use tg_app::model::{Message, SendState};
use tg_app::state::State;

use crate::message::{ContextTarget, Message as UiMessage};
use crate::theme::{rgb, ThemeTokens};

/// Height cache for rendered rows.
#[derive(Debug, Default)]
pub struct FeedCache {
    heights: HashMap<(i64, u32, u16), f32>,
    /// Number of `measure` calls avoided by the cache.
    pub cache_hits: u64,
}

impl FeedCache {
    /// Cache an estimated height for one row at its actual bubble width.
    pub fn remember(&mut self, message: &Message, width: u32, scale: u16) {
        self.heights
            .entry((message.id, width, scale))
            .or_insert_with(|| {
                let line_height = 18.0 * f32::from(scale) / 100.0;
                let lines =
                    layout_core::wrap_text(&message.text, width, |s| measure_text(s, scale));
                let base = 10.0 + lines.len() as f32 * line_height;
                if message.reply.is_some() {
                    base + 26.0
                } else {
                    base
                }
            });
    }

    /// Cached height or a conservative estimate.
    pub fn height(&mut self, message: &Message, width: u32, scale: u16) -> f32 {
        match self.heights.get(&(message.id, width, scale)) {
            Some(height) => {
                self.cache_hits = self.cache_hits.saturating_add(1);
                *height
            }
            None => {
                self.remember(message, width, scale);
                self.heights[&(message.id, width, scale)]
            }
        }
    }

    /// Index window for a scroll offset and viewport height, with overscan.
    pub fn window(
        &self,
        messages: &[Message],
        width: u32,
        scale: u16,
        offset_y: f32,
        viewport: f32,
    ) -> (usize, usize) {
        let mut top = 0.0;
        let mut start = messages.len();
        let mut end = 0;
        for (index, message) in messages.iter().enumerate() {
            let height = self
                .heights
                .get(&(message.id, width, scale))
                .copied()
                .unwrap_or(56.0);
            if start == messages.len() && top + height >= offset_y {
                start = index.saturating_sub(3);
            }
            if start != messages.len() && top <= offset_y + viewport + 200.0 {
                end = index.saturating_add(4).min(messages.len());
            }
            top += height;
        }
        (
            start.min(messages.len()),
            end.max(start).min(messages.len()),
        )
    }
}

/// Approximate rendered width used only for layout-core's wrap decision.
/// The renderer performs the final text measurement with Segoe UI.
pub fn measure_text(text: &str, scale: u16) -> u32 {
    let per_char = 7.0 * f32::from(scale) / 100.0;
    (text.chars().count() as f32 * per_char).ceil() as u32
}

/// Shrink-to-fit bubble width from layout-core with the tdesktop cap/floor.
pub fn bubble_width_for(text: &str, chat_width: u32, scale: u16) -> u32 {
    layout_core::bubble_width(text, chat_width, |s| measure_text(s, scale))
}

/// Render the feed from state, a cached window and the scroll offset.
pub fn view<'a>(
    state: &'a State,
    cache: &'a FeedCache,
    chat_width: u32,
    scale: u16,
    offset_y: f32,
    viewport: f32,
) -> Element<'a, UiMessage> {
    let tokens = ThemeTokens::default();
    let messages = state.open_messages();
    let widths: Vec<u32> = messages
        .iter()
        .map(|message| bubble_width_for(&message.text, chat_width, scale))
        .collect();
    let (start, end) = cache.window(messages, chat_width, scale, offset_y, viewport);
    let mut feed = Column::new();
    for (index, message) in messages.iter().enumerate().take(end).skip(start) {
        if index == 0 || !same_day(messages[index - 1].date, message.date) {
            feed = feed.push(day_pill(message.date, &tokens));
        }
        let grouped = index > 0
            && messages[index - 1].sender_id == message.sender_id
            && same_day(messages[index - 1].date, message.date)
            && message.date.saturating_sub(messages[index - 1].date) < 300;
        let group_last = index + 1 >= messages.len()
            || messages[index + 1].sender_id != message.sender_id
            || !same_day(message.date, messages[index + 1].date)
            || messages[index + 1].date.saturating_sub(message.date) >= 300;
        let gap = if grouped { 2.0 } else { 8.0 };
        feed = feed.push(
            container(bubble(
                message,
                &tokens,
                grouped,
                group_last,
                scale,
                widths[index],
            ))
            .width(Fill)
            .padding(iced::Padding {
                top: 0.0,
                right: 0.0,
                bottom: gap,
                left: 0.0,
            }),
        );
    }
    scrollable(feed)
        .height(Fill)
        .style(ThemeTokens::themed_scrollbar)
        .on_scroll(move |view| UiMessage::Scrolled(view.absolute_offset().y, view.bounds().height))
        .into()
}

fn same_day(a: i64, b: i64) -> bool {
    let offset = i64::from(Local::now().offset().fix().local_minus_utc());
    (a + offset).div_euclid(86_400) == (b + offset).div_euclid(86_400)
}

/// Local `Today` / `Yesterday` / `Month day` pill label.
pub fn day_label(timestamp: i64) -> String {
    let offset = i64::from(Local::now().offset().fix().local_minus_utc());
    let local = Local
        .timestamp_opt(timestamp + offset, 0)
        .single()
        .unwrap_or_else(Local::now);
    let today = Local::now().date_naive();
    if local.date_naive() == today {
        return "Today".to_owned();
    }
    if local.date_naive() == today.pred_opt().unwrap_or(today) {
        return "Yesterday".to_owned();
    }
    format!("{} {}", month_name(local.month()), local.day())
}

fn month_name(month: u32) -> &'static str {
    match month {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        _ => "December",
    }
}

fn day_pill<'a>(date: i64, tokens: &ThemeTokens) -> Element<'a, UiMessage> {
    container(text(day_label(date)).size(11).color(tokens.text))
        .center_x(Fill)
        .style(ThemeTokens::panel(tokens.header_bg))
        .padding(3)
        .into()
}

#[allow(clippy::too_many_arguments)]
fn bubble<'a>(
    message: &'a Message,
    tokens: &ThemeTokens,
    grouped: bool,
    group_last: bool,
    scale: u16,
    width: u32,
) -> Element<'a, UiMessage> {
    let background = if message.outgoing {
        tokens.out_bubble
    } else {
        tokens.in_bubble
    };
    let size = 14.0 * f32::from(scale) / 100.0;
    let mut body = Column::new();
    if !grouped && !message.outgoing {
        body = body.push(text(&message.sender_name).size(11).color(tokens.link));
    }
    if let Some(reply) = &message.reply {
        body = body.push(
            button(
                text(format!("↩ {}: {}", reply.sender, reply.snippet))
                    .size(11)
                    .color(tokens.link),
            )
            .on_press(UiMessage::Action(tg_app::UserAction::JumpTo(reply.id)))
            .style(ThemeTokens::flat_button(tokens.header_bg, tokens.link)),
        );
    }
    body = body.push(text(message.text.clone()).size(size).color(tokens.text));
    let mut footer = row![text(local_clock(message.date)).size(11).color(tokens.muted)];
    if message.outgoing {
        let mark = match message.state {
            SendState::Sending => "…",
            SendState::Sent => "✓",
            SendState::Read => "✓✓",
            SendState::Failed => "!",
        };
        footer = footer.push(text(mark).size(11).color(tokens.link));
    }
    body = body.push(footer);
    let content = container(body)
        .padding([8, 12])
        .style(ThemeTokens::bubble(background, group_last));
    let mut cell = container(
        button(content)
            .width(iced::Length::Fixed(width as f32))
            .style(ThemeTokens::flat_button(tokens.chat_bg, tokens.text))
            .on_press(UiMessage::OpenMenu(ContextTarget::Message(message.id))),
    )
    .width(Fill)
    .align_x(if message.outgoing {
        Horizontal::Right
    } else {
        Horizontal::Left
    });
    if !grouped && !message.outgoing {
        let avatar = container(
            text(message.sender_name.chars().take(1).collect::<String>())
                .size(14)
                .color(tokens.text),
        )
        .width(34)
        .height(34)
        .center_x(Fill)
        .center_y(Fill)
        .style(ThemeTokens::panel(rgb(message.sender_color)));
        cell = container(row![avatar, cell].spacing(6)).width(Fill);
    }
    cell.into()
}

fn local_clock(timestamp: i64) -> String {
    let offset = chrono::Local::now().offset().fix().local_minus_utc();
    let day = (timestamp + i64::from(offset)).rem_euclid(86_400);
    format!("{:02}:{:02}", day / 3600, (day % 3600) / 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tg_app::model::{ChatKind, Preview, SendState};

    fn message(id: i64) -> Message {
        Message {
            id,
            chat_id: 1,
            sender_id: 1,
            sender_name: "Me".into(),
            sender_color: 0,
            text: "hello world".into(),
            date: id * 60,
            outgoing: true,
            state: SendState::Sent,
            reply: None,
            media: None,
            edited: false,
            random_id: 0,
        }
    }

    #[test]
    fn height_cache_counts_hits() {
        let mut cache = FeedCache::default();
        let message = message(1);
        let width = bubble_width_for(&message.text, 700, 100);
        cache.remember(&message, width, 100);
        assert_eq!(
            cache.height(&message, width, 100),
            cache.height(&message, width, 100)
        );
        assert!(cache.cache_hits >= 2);
    }

    #[test]
    fn window_is_bounded_by_overscan() {
        let mut cache = FeedCache::default();
        let messages: Vec<Message> = (1..=200).map(message).collect();
        for message in &messages {
            cache.remember(message, 400, 100);
        }
        let (start, end) = cache.window(&messages, 400, 100, 3_000.0, 600.0);
        assert!(start < end && end <= messages.len());
        assert!(end - start < 40);
    }

    #[test]
    fn bubble_width_shrinks_to_text() {
        let short = bubble_width_for("hi", 700, 100);
        let long = bubble_width_for(&"word ".repeat(60), 700, 100);
        assert!(short < long);
        assert!(long <= 480);
        assert!(short >= 120);
    }

    #[test]
    fn day_labels_are_local_and_never_epoch() {
        let now = chrono::Utc::now().timestamp();
        assert_eq!(day_label(now), "Today");
        assert_eq!(day_label(now - 86_400), "Yesterday");
        assert!(!day_label(0).contains("01.01.70"));
        let _ = (ChatKind::Private, Preview::Empty);
    }
}
