//! Folder navigation rail (72 px by default, tdesktop
//! `windowFiltersWidth`).
//!
//! Main-menu button at the top (owner 7.5.3 screenshots), then icon plus
//! caption cells with a muted active highlight (`sideBarBgActive`), and an
//! `Edit` button at the bottom. The rail side comes from `LayoutConfig`.

use iced::widget::{button, column, container, svg, text, Column, Space};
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

    // Main menu toggle sits at the rail's top in tdesktop 7.5.3
    // (owner night screenshots), not in the sidebar or chat header.
    rail = rail.push(
        button(svg(icons::handle("menu")).width(20).height(20))
            .width(Fill)
            .height(44)
            .style(ThemeTokens::flat_button(tokens.rail_bg, tokens.muted))
            .on_press(Message::ToggleDrawer),
    );

    for folder in &state.folders {
        if folder.archived && !config.archive_in_rail {
            continue;
        }
        let active = state.active_folder == folder.id;
        // Tinted original folder glyphs first (port 0.3/2.2):
        // `folder.icon` carries the generated td base name for
        // server folders; built-ins map to their menu glyphs.
        let td_name = if folder.archived {
            "menu_archive__light".to_owned()
        } else if folder.id == 0 {
            "menu_chats__light".to_owned()
        } else {
            format!("{}__light", folder.icon)
        };
        let icon: Element<'_, Message> = match icons::td_icon(&td_name, 22) {
            Some(img) => img.into(),
            None => {
                let glyph = if folder.archived {
                    "archive"
                } else if folder.id == 0 {
                    "message-circle"
                } else {
                    "folder"
                };
                svg(icons::stateful(glyph, active))
                    .width(22)
                    .height(22)
                    .into()
            }
        };
        let caption_width = u32::from(config.rail_width).saturating_sub(10);
        let caption_text =
            layout_core::truncate_with_ellipsis(&folder.title, caption_width, |value| {
                layout_core::text_width(value, 10)
            });
        let caption = text(caption_text)
            .size(10)
            .color(if active { tokens.link } else { tokens.muted })
            .width(iced::Length::Fixed(caption_width as f32))
            .wrapping(iced::widget::text::Wrapping::None);
        let mut cell = column![icon, caption].spacing(2);
        if folder.unread > 0 {
            let badge = text(folder_badge_text(folder.unread))
                .size(9)
                .color(tokens.text);
            cell = cell.push(
                container(badge)
                    .style(ThemeTokens::badge(tokens.unread_badge))
                    .padding([1, 7])
                    .center_x(Fill),
            );
        }
        let background = if active {
            tokens.rail_active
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

    // Edit sits at the bottom of the rail (tdesktop parity); folder
    // management itself is not implemented yet, so it reports honestly.
    let edit_icon = svg(icons::stateful("pencil", false)).width(22).height(22);
    let edit_caption_width = u32::from(config.rail_width).saturating_sub(10);
    let edit_caption = text("Edit")
        .size(10)
        .color(tokens.muted)
        .width(iced::Length::Fixed(edit_caption_width as f32))
        .wrapping(iced::widget::text::Wrapping::None);
    rail = rail.push(Space::new().height(Fill)).push(
        button(column![edit_icon, edit_caption].spacing(2))
            .width(Fill)
            .style(ThemeTokens::flat_button(tokens.rail_bg, tokens.text))
            .on_press(Message::EditFolders),
    );

    container(rail)
        .width(u32::from(config.rail_width))
        .height(Fill)
        .style(ThemeTokens::panel(tokens.rail_bg))
        .into()
}

/// Rail badge text: the exact unread count (tdesktop shows e.g. 12/17/99;
/// only the Windows taskbar overlay keeps its `9+` cap).
fn folder_badge_text(unread: u32) -> String {
    unread.to_string()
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

    #[test]
    fn rail_badge_shows_exact_counts_not_a_cap() {
        assert_eq!(folder_badge_text(1), "1");
        assert_eq!(folder_badge_text(9), "9");
        assert_eq!(folder_badge_text(10), "10");
        assert_eq!(folder_badge_text(12), "12");
        assert_eq!(folder_badge_text(17), "17");
        assert_eq!(folder_badge_text(1234), "1234");
    }

    #[test]
    fn rail_builds_with_exact_badge_and_edit() {
        let mut state = State::new();
        state.folders = vec![tg_app::model::Folder {
            id: 0,
            title: "All chats".into(),
            unread: 12,
            archived: false,
            ..tg_app::model::Folder::default()
        }];
        let config = LayoutConfig::default();
        let _ = view(&state, &config);
    }
}
