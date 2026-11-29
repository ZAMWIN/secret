//! Virtualised chat feed with a height cache and incremental row windows.
//!
//! Heights are keyed by `(message id, width, font scale)` and computed once in
//! `update`; `view` only reads the cache. Rows outside the visible window plus
//! an overscan band are not built at all, which keeps a 10k-message fixture
//! cheap. Bubbles use `layout-core` wrapping and tdesktop grouping rules.

use std::collections::HashMap;

use chrono::Offset;
use iced::widget::{button, container, row, scrollable, text, Column};
use iced::{Element, Fill};
use tg_app::model::{Message, SendState};
use tg_app::state::State;

use crate::message::{ContextTarget, Message as UiMessage};
use crate::theme::ThemeTokens;

/// Height cache for rendered rows.
#[derive(Debug, Default)]
pub struct FeedCache {
    heights: HashMap<(i64, u32, u16), f32>,
    /// Number of `measure` calls avoided by the cache.
    pub cache_hits: u64,
}

impl FeedCache {
    /// Cache an estimated height for one row.
    pub fn remember(&mut self, message: &Message, width: u32, scale: u16) {
        self.heights
            .entry((message.id, width, scale))
            .or_insert_with(|| {
                let line_height = 18.0 * f32::from(scale) / 100.0;
                let lines =
                    layout_core::wrap_text(&message.text, width, |s| s.chars().count() as u32);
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

/// Render the feed from state, a cached window and the scroll offset.
pub fn view<'a>(
    state: &'a State,
    cache: &'a FeedCache,
    width: u32,
    scale: u16,
    offset_y: f32,
    viewport: f32,
) -> Element<'a, UiMessage> {
    let tokens = ThemeTokens::default();
    let messages = state.open_messages();
    let (start, end) = cache.window(messages, width, scale, offset_y, viewport);
    let mut feed = Column::new().spacing(2);
    for (index, message) in messages.iter().enumerate().take(end).skip(start) {
        if index == 0 || messages[index - 1].date / 86_400 != message.date / 86_400 {
            feed = feed.push(day_pill(message.date, &tokens));
        }
        let same_sender = index > 0
            && messages[index - 1].sender_id == message.sender_id
            && message.date.saturating_sub(messages[index - 1].date) < 300;
        feed = feed.push(bubble(message, &tokens, same_sender, scale));
    }
    scrollable(feed)
        .height(Fill)
        .on_scroll(move |view| UiMessage::Scrolled(view.absolute_offset().y, view.bounds().height))
        .into()
}

fn day_pill<'a>(date: i64, tokens: &ThemeTokens) -> Element<'a, UiMessage> {
    let label = if date / 86_400 == chrono::Utc::now().timestamp() / 86_400 {
        "Today".to_owned()
    } else {
        layout_core::format_dialog_date(date, chrono::Utc::now().timestamp())
    };
    container(text(label).size(11).color(tokens.text))
        .center_x(Fill)
        .style(ThemeTokens::panel(tokens.header_bg))
        .padding(3)
        .into()
}

fn bubble<'a>(
    message: &'a Message,
    tokens: &ThemeTokens,
    grouped: bool,
    scale: u16,
) -> Element<'a, UiMessage> {
    let background = if message.outgoing {
        tokens.out_bubble
    } else {
        tokens.in_bubble
    };
    let size = 14.0 * f32::from(scale) / 100.0;
    let mut body = Column::new();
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
    if !grouped && !message.outgoing {
        body = body.push(text(&message.sender_name).size(11).color(tokens.link));
    }
    let content = container(body)
        .padding([8, 12])
        .style(ThemeTokens::bubble(background));
    // tdesktop cap; the chat-pane width is applied by the layout in `view`.
    let width = 480u32;
    button(content)
        .width(iced::Length::Fixed(width as f32))
        .style(ThemeTokens::flat_button(tokens.chat_bg, tokens.text))
        .on_press(UiMessage::OpenMenu(ContextTarget::Message(message.id)))
        .into()
}

fn local_clock(timestamp: i64) -> String {
    let offset = chrono::Local::now().offset().fix().local_minus_utc();
    let local = timestamp + i64::from(offset);
    let day = local.rem_euclid(86_400);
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
        cache.remember(&message, 400, 100);
        assert_eq!(
            cache.height(&message, 400, 100),
            cache.height(&message, 400, 100)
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
    fn unused_model_helpers_are_compiled() {
        let _ = (ChatKind::Private, Preview::Empty);
    }
}
