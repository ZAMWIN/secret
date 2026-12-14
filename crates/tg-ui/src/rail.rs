//! Folder navigation rail (72 px by default, tdesktop
//! `windowFiltersWidth`).
//!
//! Main-menu button at the top (owner 7.5.3 screenshots), then icon plus
//! caption cells with a muted active highlight (`sideBarBgActive`), and an
//! `Edit` button at the bottom. The rail side comes from `LayoutConfig`.

use iced::widget::{button, column, container, scrollable, stack, svg, text, Column};
use iced::{Element, Fill};
use tg_app::layout_config::LayoutConfig;
use tg_app::state::State;
use tg_app::UserAction;

use crate::icons;
use crate::message::Message;
use crate::theme::ThemeTokens;

/// Render the rail from state and layout data.
#[must_use]
pub fn view<'a>(state: &'a State, config: &'a LayoutConfig) -> Element<'a, Message> {
    let tokens = ThemeTokens::default();
    let mut rail = Column::new().width(Fill);

    // Main menu toggle sits at the rail's top in tdesktop 7.5.3
    // (owner night screenshots), not in the sidebar or chat header.
    rail = rail.push(
        button(
            container(icons::icon("menu", 20).style(move |_, _| svg::Style {
                color: Some(tokens.muted),
            }))
            .center(Fill),
        )
        .width(Fill)
        .height(u32::from(config.header_height))
        .padding(0)
        .style(tokens.list_row(tokens.rail_bg, false))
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
        let tint = if active && tokens.rail_bg.r < 0.5 {
            "light"
        } else {
            "muted"
        };
        let base = if folder.archived {
            "menu_archive"
        } else if folder.id == 0 {
            "folders_folders_all"
        } else {
            &folder.icon
        };
        let td_name = format!("{base}__{tint}");
        let icon: Element<'_, Message> = if let Some(img) = icons::td_icon(&td_name, 22) {
            img.into()
        } else {
            let glyph = if folder.archived {
                "archive"
            } else if folder.id == 0 {
                "message-circle"
            } else {
                "folder"
            };
            svg(icons::stateful(glyph, active))
                .style(move |_, _| svg::Style {
                    color: Some(if active { tokens.link } else { tokens.muted }),
                })
                .width(22)
                .height(22)
                .into()
        };
        let caption_width = u32::from(config.rail_width).saturating_sub(10);
        let caption_text =
            layout_core::truncate_with_ellipsis(&folder.title, caption_width, |value| {
                layout_core::text_width(value, 10)
            });
        let caption = text(caption_text)
            .size(10)
            .color(if active { tokens.link } else { tokens.muted })
            .center()
            .width(Fill)
            .wrapping(iced::widget::text::Wrapping::None);
        let mut glyph = stack![container(icon).center_x(Fill).center_y(28)];
        if folder.unread > 0 {
            let badge = text(folder_badge_text(folder.unread))
                .size(10)
                .color(iced::Color::WHITE);
            glyph = glyph.push(
                container(
                    container(badge)
                        .style(ThemeTokens::badge(tokens.unread_badge))
                        .padding([1, 5]),
                )
                .align_right(Fill)
                .padding([0, 6]),
            );
        }
        let cell = column![glyph, caption]
            .spacing(2)
            .align_x(iced::Center)
            .width(Fill);
        let background = if active {
            tokens.rail_active
        } else {
            tokens.rail_bg
        };
        rail = rail.push(
            button(container(cell).center(Fill))
                .width(Fill)
                .height(60)
                .padding(0)
                .style(tokens.list_row(background, active))
                .on_press(Message::Action(UserAction::SelectFolder(folder.id))),
        );
    }

    let edit_icon = icons::icon("pencil", 20).style(move |_, _| svg::Style {
        color: Some(tokens.muted),
    });
    let edit_caption = text("Edit")
        .size(10)
        .color(tokens.muted)
        .center()
        .width(Fill)
        .wrapping(iced::widget::text::Wrapping::None);
    rail = rail.push(
        button(
            container(
                column![edit_icon, edit_caption]
                    .spacing(5)
                    .align_x(iced::Center),
            )
            .center(Fill),
        )
        .width(Fill)
        .height(60)
        .padding(0)
        .style(tokens.list_row(tokens.rail_bg, false))
        .on_press(Message::EditFolders),
    );

    container(scrollable(rail).style(ThemeTokens::themed_scrollbar))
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
