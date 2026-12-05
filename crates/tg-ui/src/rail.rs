//! Folder navigation rail (60 px by default).
//!
//! Icon plus caption, a small unread badge, an active highlight and an `Edit`
//! button at the bottom. The rail side comes from `LayoutConfig`.

use iced::widget::{button, column, container, svg, text, Column};
use iced::{Element, Fill};
use tg_app::layout_config::LayoutConfig;
use tg_app::state::State;
use tg_app::UserAction;

use crate::icons;
use crate::message::Message;
use crate::theme::ThemeTokens;

/// Render the rail from state and layout data.
pub fn view<'a>(state: &'a State, config: &'a LayoutConfig) -> Element<'a, Message> {
    let tokens = ThemeTokens::default();
    let mut rail = Column::new().width(Fill).height(Fill).spacing(4).padding(4);

    for folder in &state.folders {
        if folder.archived && !config.archive_in_rail {
            continue;
        }
        let active = state.active_folder == folder.id;
        let glyph = if folder.archived {
            "archive"
        } else if folder.id == 0 {
            "message-circle"
        } else {
            "folder"
        };
        let icon = svg(icons::stateful(glyph, active)).width(22).height(22);
        let caption_width = u32::from(config.rail_width).saturating_sub(10);
        let caption_text =
            layout_core::truncate_with_ellipsis(&folder.title, caption_width, |value| {
                layout_core::text_width(value, 10)
            });
        let caption = text(caption_text)
            .size(10)
            .color(if active { tokens.text } else { tokens.muted })
            .width(iced::Length::Fixed(caption_width as f32))
            .wrapping(iced::widget::text::Wrapping::None);
        let mut cell = column![icon, caption].spacing(2);
        if folder.unread > 0 {
            let badge = text(if folder.unread > 9 {
                "9+".into()
            } else {
                folder.unread.to_string()
            })
            .size(9)
            .color(tokens.text);
            cell = cell.push(
                container(badge)
                    .style(ThemeTokens::panel(tokens.unread_badge))
                    .padding(2)
                    .center_x(Fill),
            );
        }
        let background = if active {
            tokens.accent
        } else {
            tokens.rail_bg
        };
        rail = rail.push(
            button(cell)
                .width(Fill)
                .style(ThemeTokens::flat_button(background, tokens.text))
                .on_press(Message::Action(UserAction::SelectFolder(folder.id))),
        );
    }

    container(rail)
        .width(u32::from(config.rail_width))
        .height(Fill)
        .style(ThemeTokens::panel(tokens.rail_bg))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_icon_names_are_vendored() {
        for name in ["archive", "message-circle", "folder", "pencil"] {
            assert!(icons::path(name).exists());
        }
    }
}
