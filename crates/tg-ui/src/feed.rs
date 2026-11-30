//! Chat feed with stable, renderer-measured scroll geometry.

use chrono::{Local, NaiveDate, TimeZone as _};
use iced::widget::{
    button, column, container, lazy, operation, row, scrollable, text, Column, Space,
};
use iced::{Element, Fill, Task};
use tg_app::model::{Message, SendState};
use tg_app::state::State;

use crate::message::{ContextTarget, Message as UiMessage};
use crate::theme::{rgb, ThemeTokens};

const SCROLL_ID: &str = "chat-history";
const FEED_AVATAR_SIZE: u32 = 34;
const FEED_AVATAR_GUTTER: f32 = 40.0;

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

/// Approximate rendered width for the bubble's shrink-to-fit calculation.
pub fn measure_text(text: &str, scale: u16) -> u32 {
    let per_char = 7.0 * f32::from(scale) / 100.0;
    (text.chars().count() as f32 * per_char).ceil() as u32
}

/// Shrink-to-fit bubble width, constrained by the available chat width.
pub fn bubble_width_for(text: &str, chat_width: u32, scale: u16) -> u32 {
    layout_core::bubble_width(text, chat_width, |s| measure_text(s, scale))
}

fn bubble_text_width(width: u32) -> u32 {
    width.saturating_sub(24)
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
    let today = Local::now().date_naive();
    let rows = lazy(
        (
            state.selected,
            revision,
            chat_width,
            scale,
            today,
            menu_target,
            pending_delete,
        ),
        move |_| {
            build_rows(
                messages,
                chat_width,
                scale,
                today,
                menu_target,
                pending_delete,
            )
        },
    );
    scrollable(rows)
        .id(SCROLL_ID)
        .width(Fill)
        .height(Fill)
        .anchor_bottom()
        .style(ThemeTokens::themed_scrollbar)
        .into()
}

fn build_rows(
    messages: &[Message],
    chat_width: u32,
    scale: u16,
    today: NaiveDate,
    menu_target: Option<ContextTarget>,
    pending_delete: Option<(i64, i64)>,
) -> Element<'static, UiMessage> {
    let tokens = ThemeTokens::default();
    let times: Vec<_> = messages
        .iter()
        .map(|message| Local.timestamp_opt(message.date, 0).single())
        .collect();
    let day = |index: usize| times[index].map(|time| time.date_naive());
    let mut feed = Column::new().width(Fill);
    for (index, message) in messages.iter().enumerate() {
        if let Some(date) = day(index).filter(|&date| index == 0 || day(index - 1) != Some(date)) {
            feed = feed.push(day_pill(date, today, &tokens));
        }
        let same_group = |left: usize, right: usize| {
            messages[left].sender_id == messages[right].sender_id
                && day(left) == day(right)
                && messages[right].date.saturating_sub(messages[left].date) < 300
        };
        let grouped = index > 0 && same_group(index - 1, index);
        let group_last = index + 1 == messages.len() || !same_group(index, index + 1);
        let clock = times[index]
            .map(|time| time.format("%H:%M").to_string())
            .unwrap_or_default();
        let item = bubble(
            message,
            &tokens,
            grouped,
            group_last,
            scale,
            bubble_width_for(&message.text, chat_width, scale),
            clock,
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
            bottom: if grouped { 2.0 } else { 8.0 },
            ..iced::Padding::ZERO
        }));
    }
    feed.into()
}

/// Local `Today` / `Yesterday` / `Month day` pill label.
pub fn day_label(timestamp: i64) -> String {
    let today = Local::now().date_naive();
    Local
        .timestamp_opt(timestamp, 0)
        .single()
        .map(|time| label_for_day(time.date_naive(), today))
        .unwrap_or_default()
}

fn label_for_day(date: NaiveDate, today: NaiveDate) -> String {
    if date == today {
        "Today".to_owned()
    } else if Some(date) == today.pred_opt() {
        "Yesterday".to_owned()
    } else {
        date.format("%B %-d").to_string()
    }
}

fn day_pill(
    date: NaiveDate,
    today: NaiveDate,
    tokens: &ThemeTokens,
) -> Element<'static, UiMessage> {
    container(text(label_for_day(date, today)).size(11).color(tokens.text))
        .center_x(Fill)
        .style(ThemeTokens::panel(tokens.header_bg))
        .padding(3)
        .into()
}

fn bubble(
    message: &Message,
    tokens: &ThemeTokens,
    grouped: bool,
    group_last: bool,
    scale: u16,
    width: u32,
    clock: String,
) -> Element<'static, UiMessage> {
    let background = if message.outgoing {
        tokens.out_bubble
    } else {
        tokens.in_bubble
    };
    let size = 14.0 * f32::from(scale) / 100.0;
    let text_width = bubble_text_width(width);
    let mut body = Column::new().width(iced::Length::Fixed(text_width as f32));
    if !grouped && !message.outgoing {
        body = body.push(
            text(message.sender_name.clone())
                .size(11)
                .color(rgb(message.sender_color))
                .width(iced::Length::Fixed(text_width as f32)),
        );
    }
    if let Some(reply) = &message.reply {
        body = body.push(
            button(
                text(format!("↩ {}: {}", reply.sender, reply.snippet))
                    .size(11)
                    .color(tokens.link)
                    .width(iced::Length::Fixed(text_width as f32)),
            )
            .on_press(UiMessage::Action(tg_app::UserAction::JumpTo(reply.id)))
            .style(ThemeTokens::flat_button(tokens.header_bg, tokens.link)),
        );
    }
    body = body.push(
        text(message.text.clone())
            .size(size)
            .color(tokens.text)
            .width(iced::Length::Fixed(text_width as f32)),
    );
    let mut footer = row![text(clock).size(11).color(tokens.muted)];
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
    let bubble = button(content)
        .width(iced::Length::Fixed(width as f32))
        .style(ThemeTokens::flat_button(tokens.chat_bg, tokens.text))
        .on_press(UiMessage::OpenMenu(ContextTarget::Message {
            chat: message.chat_id,
            id: message.id,
        }));
    let spacer = Space::new().width(Fill);
    let line = if message.outgoing {
        row![spacer, bubble].width(Fill)
    } else {
        let leading: Element<'static, UiMessage> = if group_last {
            container(
                text(message.sender_name.chars().take(1).collect::<String>())
                    .size(14)
                    .color(tokens.text),
            )
            .center(FEED_AVATAR_SIZE)
            .style(ThemeTokens::avatar(rgb(message.sender_color)))
            .into()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bubble_text_uses_the_inner_width_for_wrapping() {
        assert_eq!(bubble_text_width(120), 96);
        assert_eq!(bubble_text_width(480), 456);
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
        let now = Local::now();
        let today = now.date_naive();
        let yesterday = today.pred_opt().expect("previous date");
        assert_eq!(day_label(now.timestamp()), "Today");
        assert_eq!(label_for_day(yesterday, today), "Yesterday");
        assert!(!day_label(0).contains("01.01.70"));
    }
}
