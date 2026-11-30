//! Dialog list with tdesktop row metrics and the sidebar deltas D1–D7.
//!
//! Rows are 68 px with a 48 px letter avatar; names and previews are forced to
//! one line with an ellipsis. Groups colour the sender prefix, media gets an
//! icon plus coloured caption, unread badges follow mute state and pinned chats
//! show a pin glyph instead of an emoji.

use std::ops::Range;

use chrono::Offset;
use iced::widget::{button, container, row, scrollable, svg, text, text_input, Column, Space};
use iced::{Element, Fill};
use tg_app::layout_config::LayoutConfig;
use tg_app::model::Preview;
use tg_app::state::State;
use tg_app::UserAction;

use crate::icons;
use crate::message::{ContextTarget, Message};
use crate::theme::{rgb, ThemeTokens};

pub(crate) const SCROLL_ID: &str = "dialog-list";
const ROW_HEIGHT: f32 = 68.0;
const OVERSCAN: usize = 4;

/// Render the sidebar from state and configured width.
pub fn view<'a>(
    state: &'a State,
    config: &'a LayoutConfig,
    offset: f32,
    viewport: f32,
) -> Element<'a, Message> {
    let tokens = ThemeTokens::default();
    let search = text_input("Search", &state.query)
        .on_input(Message::SearchInput)
        .padding(8)
        .width(Fill);
    let archived = usize::from(state.active_folder == 1);
    let chats: Vec<_> = state.visible_chat_rows().collect();
    let count = archived + chats.len();
    let window = row_window(count, offset, viewport);
    let mut list = Column::new().width(Fill);
    list = list.push(Space::new().height(window.start as f32 * ROW_HEIGHT));
    if archived != 0 && window.contains(&0) {
        list = list.push(archived_row(state, &tokens));
    }
    let now = chrono::Local::now();
    let utc_offset = now.offset().fix().local_minus_utc();
    for chat in &chats[window.start.saturating_sub(archived)..window.end.saturating_sub(archived)] {
        let date = layout_core::format_dialog_date_at(chat.date, now.timestamp(), utc_offset);
        list = list.push(dialog_row(chat, date, &tokens));
    }
    list = list.push(Space::new().height((count - window.end) as f32 * ROW_HEIGHT));

    container(
        Column::new()
            .push(search)
            .push(
                scrollable(list)
                    .id(SCROLL_ID)
                    .width(Fill)
                    .height(Fill)
                    .on_scroll(|viewport| Message::SidebarScrolled {
                        offset: viewport.absolute_offset().y,
                        height: viewport.bounds().height,
                    })
                    .style(ThemeTokens::themed_scrollbar),
            )
            .spacing(6),
    )
    .width(u32::from(config.clamp_sidebar(config.sidebar_width)))
    .height(Fill)
    .padding(6)
    .style(ThemeTokens::panel(tokens.sidebar_bg))
    .into()
}

fn row_window(count: usize, offset: f32, viewport: f32) -> Range<usize> {
    let max_offset = (count as f32 * ROW_HEIGHT - viewport).max(0.0);
    let offset = offset.clamp(0.0, max_offset);
    let start = (offset / ROW_HEIGHT) as usize;
    let end = ((offset + viewport) / ROW_HEIGHT).ceil() as usize;
    start.saturating_sub(OVERSCAN)..end.saturating_add(OVERSCAN).min(count)
}

fn semibold() -> iced::Font {
    iced::Font {
        weight: iced::font::Weight::Semibold,
        ..iced::Font::default()
    }
}

/// Cut a label to one line; tdesktop ellipsises rather than wrapping.
pub fn ellipsis(value: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut indices = value.char_indices().skip(max_chars - 1);
    let Some((end, _)) = indices.next() else {
        return value.to_owned();
    };
    if indices.next().is_none() {
        return value.to_owned();
    }
    let mut out = value[..end].to_owned();
    out.push('…');
    out
}

fn dialog_row(
    chat: &tg_app::model::Chat,
    date: String,
    tokens: &ThemeTokens,
) -> Element<'static, Message> {
    let badge = if chat.muted {
        tokens.muted
    } else {
        tokens.unread_badge
    };
    let name = text(ellipsis(&chat.title, 22))
        .font(semibold())
        .size(14)
        .color(tokens.text)
        .width(Fill);
    let mut head = row![name, text(date).size(12).color(tokens.muted)];
    if chat.pinned {
        head = head.push(svg(icons::handle("map-pin")).width(12).height(12));
    }
    let mut body = Column::new()
        .spacing(3)
        .push(head)
        .push(preview_row(&chat.preview, tokens));
    if !chat.draft.is_empty() {
        body = body.push(
            text(ellipsis(&format!("Draft: {}", chat.draft), 34))
                .size(12)
                .color(tokens.danger),
        );
    }
    let avatar = container(text(chat.initials.clone()).size(18).color(tokens.text))
        .width(48)
        .height(48)
        .center_x(Fill)
        .center_y(Fill)
        .style(ThemeTokens::panel(rgb(chat.color)));
    let mut content = row![avatar, body].spacing(10).padding([8, 8]);
    if chat.unread > 0 {
        content = content.push(
            container(
                text(if chat.unread > 9 {
                    "9+".into()
                } else {
                    chat.unread.to_string()
                })
                .size(11)
                .color(tokens.text),
            )
            .style(ThemeTokens::panel(badge))
            .padding(4)
            .center_y(Fill),
        );
    }
    button(container(content).height(Fill))
        .width(Fill)
        .height(ROW_HEIGHT)
        .padding(0)
        .clip(true)
        .style(ThemeTokens::flat_button(tokens.sidebar_bg, tokens.text))
        .on_press(Message::Action(UserAction::SelectChat(chat.id)))
        .into()
}

fn preview_row(preview: &Preview, tokens: &ThemeTokens) -> Element<'static, Message> {
    match preview {
        Preview::Sender {
            name,
            color,
            text: body,
        } => row![
            text(format!("{}:", ellipsis(name, 12)))
                .size(13)
                .color(rgb(*color)),
            text(ellipsis(body, 26)).size(13).color(tokens.muted),
        ]
        .spacing(2)
        .into(),
        Preview::Media { kind, caption } => {
            let label = if caption.is_empty() {
                kind.label().to_owned()
            } else {
                format!("{}: {caption}", kind.label())
            };
            row![
                svg(icons::handle("file-image")).width(14).height(14),
                text(ellipsis(&label, 32)).size(13).color(tokens.link),
            ]
        }
        .spacing(4)
        .into(),
        Preview::Draft(body) => text(ellipsis(&format!("Draft: {body}"), 32))
            .size(13)
            .color(tokens.danger)
            .into(),
        other => text(ellipsis(&other.label(), 32))
            .size(13)
            .color(tokens.muted)
            .into(),
    }
}

fn archived_row(state: &State, tokens: &ThemeTokens) -> Element<'static, Message> {
    let count = state.chats.iter().filter(|chat| chat.archived).count();
    let avatar = container(svg(icons::handle("archive-fill")).width(26).height(26))
        .width(48)
        .height(48)
        .center_x(Fill)
        .center_y(Fill)
        .style(ThemeTokens::panel(tokens.accent));
    let body = Column::new()
        .spacing(3)
        .push(
            text("Archived")
                .font(semibold())
                .size(14)
                .color(tokens.text),
        )
        .push(
            text(ellipsis(&format!("...and {count} more chats"), 32))
                .size(13)
                .color(tokens.muted),
        );
    button(container(row![avatar, body].spacing(10).padding([8, 8])).height(Fill))
        .width(Fill)
        .height(ROW_HEIGHT)
        .padding(0)
        .clip(true)
        .style(ThemeTokens::flat_button(tokens.sidebar_bg, tokens.text))
        .on_press(Message::OpenMenu(ContextTarget::Chat(1)))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thousand_dialogs_keep_constant_scroll_height_and_reach_the_last_row() {
        let count = 1_000;
        let viewport = 600.0;
        for offset in [0.0, 31_234.0, count as f32 * ROW_HEIGHT - viewport] {
            let window = row_window(count, offset, viewport);
            assert!(window.len() <= 20, "built {} rows", window.len());
            assert_eq!(
                (window.start + window.len() + count - window.end) as f32 * ROW_HEIGHT,
                count as f32 * ROW_HEIGHT
            );
        }
        assert_eq!(row_window(count, 67_400.0, viewport).end, count);
    }

    #[test]
    fn shrinking_the_list_keeps_rows_visible_at_a_stale_scroll_offset() {
        assert_eq!(row_window(2, 67_400.0, 600.0), 0..2);
        assert_eq!(row_window(0, 67_400.0, 600.0), 0..0);
    }

    #[test]
    fn dialog_time_for_recent_is_a_clock_not_epoch() {
        let now = chrono::Local::now();
        let label = layout_core::format_dialog_date_at(
            now.timestamp() - 3_600,
            now.timestamp(),
            now.offset().fix().local_minus_utc(),
        );
        assert!(!label.contains("01.01.70"), "got {label}");
        assert!(label.contains(':'));
    }

    #[test]
    fn ellipsis_keeps_one_line() {
        let label = ellipsis("Saved Messages", 8);
        assert!(!label.contains('\n'));
        assert!(label.ends_with('…'));
    }
}
