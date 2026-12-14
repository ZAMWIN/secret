//! Night and day palettes shared by the shell and its widgets.

use iced::widget::{button, container, scrollable, text_input};
use iced::{color, Color, Theme};

/// All colours used by the shell.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeTokens {
    pub window_bg: Color,
    pub chat_bg: Color,
    pub rail_bg: Color,
    /// tdesktop `sideBarBgActive`: the active folder cell in the rail.
    pub rail_active: Color,
    /// tdesktop `dialogsBgOver`: the sidebar search pill fill.
    pub search_bg: Color,
    /// tdesktop `dialogsBgActive`: the selected dialog row.
    pub dialog_active: Color,
    pub sidebar_bg: Color,
    pub header_bg: Color,
    pub in_bubble: Color,
    pub out_bubble: Color,
    /// tdesktop `msgInDateFg` / `msgOutDateFg`: footer clock colours.
    pub msg_in_date: Color,
    pub msg_out_date: Color,
    /// Day-separator pill fill (tdesktop `historyPinnedBg` family).
    pub date_pill_bg: Color,
    pub accent: Color,
    pub link: Color,
    pub text: Color,
    pub muted: Color,
    pub divider: Color,
    pub unread_badge: Color,
    pub online: Color,
    pub danger: Color,
}

thread_local! {
    /// Active theme override set by the shell from preferences;
    /// `None` means the dark night defaults. Views run on the UI
    /// thread, so a thread-local is enough and keeps the many
    /// `ThemeTokens::default()` call sites working unchanged.
    static ACTIVE_THEME: std::cell::RefCell<Option<ThemeTokens>> =
        const { std::cell::RefCell::new(None) };
}

/// Select the active token set by preference (`true` = day/light).
pub fn set_active_theme(light: bool) {
    let tokens = if light {
        ThemeTokens::day()
    } else {
        ThemeTokens::dark()
    };
    ACTIVE_THEME.with(|active| *active.borrow_mut() = Some(tokens));
}

impl Default for ThemeTokens {
    fn default() -> Self {
        ACTIVE_THEME.with(|active| active.borrow().unwrap_or_else(Self::dark))
    }
}

impl ThemeTokens {
    /// Shipped night theme defaults (the historical `default()` body).
    const fn dark() -> Self {
        Self {
            window_bg: color!(0x17, 0x21, 0x2b),
            chat_bg: color!(0x0e, 0x16, 0x21),
            rail_bg: color!(0x0e, 0x16, 0x21),
            rail_active: color!(0x25, 0x30, 0x3e),
            search_bg: color!(0x20, 0x2b, 0x36),
            dialog_active: color!(0x2b, 0x52, 0x78),
            sidebar_bg: color!(0x17, 0x21, 0x2b),
            header_bg: color!(0x17, 0x21, 0x2b),
            in_bubble: color!(0x18, 0x25, 0x33),
            out_bubble: color!(0x2b, 0x52, 0x78),
            msg_in_date: color!(0x6d, 0x7f, 0x8f),
            msg_out_date: color!(0x7d, 0xa8, 0xd3),
            date_pill_bg: color!(0x1b, 0x27, 0x34),
            accent: color!(0x52, 0x88, 0xc1),
            link: color!(0x6a, 0xb3, 0xf3),
            text: color!(0xf5, 0xf5, 0xf5),
            muted: color!(0x70, 0x84, 0x99),
            divider: Color {
                a: 0.08,
                ..color!(0xff, 0xff, 0xff)
            },
            unread_badge: color!(0x40, 0x82, 0xbc),
            online: color!(0x4d, 0xcd, 0x5e),
            danger: color!(0xe5, 0x39, 0x35),
        }
    }

    /// Shipped day-blue theme values (generator `-Day -Emit` output;
    /// `rail_active` is a documented day override — the palette
    /// fallback is the night sidebar value, unusable on white).
    #[must_use]
    pub const fn day() -> Self {
        Self {
            window_bg: color!(0xff, 0xff, 0xff),
            chat_bg: color!(0x74, 0xb4, 0xe0),
            rail_bg: color!(0xff, 0xff, 0xff),
            rail_active: color!(0xe9, 0xef, 0xf3),
            search_bg: color!(0xf1, 0xf1, 0xf1),
            dialog_active: color!(0x41, 0x9f, 0xd9),
            sidebar_bg: color!(0xff, 0xff, 0xff),
            header_bg: color!(0xff, 0xff, 0xff),
            in_bubble: color!(0xff, 0xff, 0xff),
            out_bubble: color!(0xde, 0xf1, 0xfd),
            msg_in_date: color!(0xa0, 0xac, 0xb6),
            msg_out_date: color!(0x86, 0xa8, 0xc2),
            date_pill_bg: color!(0xff, 0xff, 0xff),
            accent: color!(0x40, 0xa7, 0xe3),
            link: color!(0x16, 0x8a, 0xcd),
            text: color!(0x00, 0x00, 0x00),
            muted: color!(0x99, 0x99, 0x99),
            divider: Color {
                a: 0.08,
                ..color!(0x00, 0x00, 0x00)
            },
            unread_badge: color!(0x40, 0xa7, 0xe3),
            online: color!(0x4d, 0xcd, 0x5e),
            danger: color!(0xe5, 0x39, 0x35),
        }
    }
}

/// Convert a `0xRRGGBB` peer colour into an Iced colour.
#[must_use]
pub fn rgb(value: u32) -> Color {
    let [_, r, g, b] = value.to_be_bytes();
    Color::from_rgb8(r, g, b)
}

impl ThemeTokens {
    /// Iced theme selector; the token table drives the actual widget styles.
    #[must_use]
    pub fn theme() -> Theme {
        if Self::default().window_bg.r > 0.5 {
            Theme::Light
        } else {
            Theme::Dark
        }
    }

    /// Edge-to-edge list rows keep the selected fill when hovered.
    pub fn list_row(
        &self,
        background: Color,
        selected: bool,
    ) -> impl Fn(&Theme, button::Status) -> button::Style + 'static {
        let hover = self.search_bg;
        let text_color = self.text;
        move |_, status| button::Style {
            background: Some(
                if !selected && matches!(status, button::Status::Hovered | button::Status::Pressed)
                {
                    hover
                } else {
                    background
                }
                .into(),
            ),
            text_color,
            ..button::Style::default()
        }
    }

    /// Container style with a flat background.
    pub fn panel(background: Color) -> impl Fn(&Theme) -> container::Style {
        move |_theme| container::Style {
            background: Some(background.into()),
            ..container::Style::default()
        }
    }

    /// Modal card (owner Settings/Proxy screenshots): 12 px corners,
    /// thin divider border, soft shadow on the window background.
    pub fn card(background: Color, border: Color) -> impl Fn(&Theme) -> container::Style {
        move |_theme| container::Style {
            background: Some(background.into()),
            border: iced::Border {
                radius: 12.0.into(),
                width: 1.0,
                color: border,
            },
            shadow: iced::Shadow {
                color: iced::Color {
                    a: 0.35,
                    ..iced::Color::BLACK
                },
                offset: iced::Vector::new(0.0, 4.0),
                blur_radius: 12.0,
            },
            ..container::Style::default()
        }
    }

    /// Unread counter pill (tdesktop `dialogsUnreadHeight` 19 px):
    /// fully rounded ends, unlike the square panel used before.
    pub fn badge(background: Color) -> impl Fn(&Theme) -> container::Style {
        move |_theme| container::Style {
            background: Some(background.into()),
            border: iced::Border {
                radius: 999.0.into(),
                ..iced::Border::default()
            },
            ..container::Style::default()
        }
    }

    /// Search field inside the sidebar pill: transparent fill, muted
    /// placeholder/icon, no border (the pill container paints those).
    pub fn search_input(
        foreground: Color,
        selection: Color,
    ) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
        move |_theme, _status| text_input::Style {
            background: Color::TRANSPARENT.into(),
            border: iced::Border::default(),
            icon: foreground,
            placeholder: foreground,
            value: foreground,
            selection,
        }
    }

    /// Composer field on the flat bottom bar: transparent fill, no
    /// border, placeholder muted, typed text full strength.
    pub fn ghost_input(
        placeholder: Color,
        value: Color,
        selection: Color,
    ) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
        move |_theme, _status| text_input::Style {
            background: Color::TRANSPARENT.into(),
            border: iced::Border::default(),
            icon: placeholder,
            placeholder,
            value,
            selection,
        }
    }

    /// Round accent button (composer send): fully rounded ends.
    pub fn round_button(
        background: Color,
        foreground: Color,
    ) -> impl Fn(&Theme, button::Status) -> button::Style {
        move |_theme, _status| button::Style {
            background: Some(background.into()),
            text_color: foreground,
            border: iced::Border {
                radius: 999.0.into(),
                ..iced::Border::default()
            },
            ..button::Style::default()
        }
    }

    /// Circular avatar background for fixed-size containers. The
    /// radius is effectively infinite so any container size (46 px
    /// rows, 112 px profile) clips to a true circle, not a squircle.
    pub fn avatar(background: Color) -> impl Fn(&Theme) -> container::Style {
        move |_theme| container::Style {
            background: Some(background.into()),
            border: iced::Border {
                radius: 999.0.into(),
                ..iced::Border::default()
            },
            ..container::Style::default()
        }
    }

    /// Bubble style: 16 px corners, a 4 px tail corner on the group's
    /// last bubble (bottom-right outgoing, bottom-left incoming —
    /// owner night screenshot), and a soft drop shadow.
    pub fn bubble(
        background: Color,
        outgoing: bool,
        group_last: bool,
    ) -> impl Fn(&Theme) -> container::Style {
        move |_theme| container::Style {
            background: Some(background.into()),
            border: iced::Border {
                radius: if group_last && outgoing {
                    iced::border::Radius {
                        top_left: 16.0,
                        top_right: 16.0,
                        bottom_right: 4.0,
                        bottom_left: 16.0,
                    }
                } else if group_last {
                    iced::border::Radius {
                        top_left: 16.0,
                        top_right: 16.0,
                        bottom_right: 16.0,
                        bottom_left: 4.0,
                    }
                } else {
                    iced::border::Radius::from(16.0)
                },
                ..iced::Border::default()
            },
            shadow: iced::Shadow {
                color: iced::Color {
                    a: 0.28,
                    ..iced::Color::BLACK
                },
                offset: iced::Vector::new(0.0, 1.0),
                blur_radius: 3.0,
            },
            ..container::Style::default()
        }
    }

    /// Thin themed scrollbar: transparent track, 8 px thumb, 4 px radius.
    #[must_use]
    pub fn themed_scrollbar(_theme: &Theme, status: scrollable::Status) -> scrollable::Style {
        let tokens = Self::default();
        let hovered = matches!(
            status,
            scrollable::Status::Hovered {
                is_vertical_scrollbar_hovered: true,
                ..
            }
        );
        let thumb = if hovered {
            tokens.accent
        } else if tokens.window_bg.r > 0.5 {
            color!(0xc9, 0xd6, 0xe2)
        } else {
            color!(0x2b, 0x3a, 0x4a)
        };
        let rail = scrollable::Rail {
            background: Some(Color::TRANSPARENT.into()),
            border: iced::Border {
                radius: 4.0.into(),
                width: 8.0,
                color: Color::TRANSPARENT,
            },
            scroller: scrollable::Scroller {
                background: thumb.into(),
                border: iced::Border {
                    radius: 4.0.into(),
                    ..iced::Border::default()
                },
            },
        };
        scrollable::Style {
            container: container::Style::default(),
            vertical_rail: rail,
            horizontal_rail: rail,
            gap: None,
            auto_scroll: scrollable::AutoScroll {
                background: tokens.header_bg.into(),
                border: iced::Border {
                    radius: 4.0.into(),
                    ..iced::Border::default()
                },
                shadow: iced::Shadow::default(),
                icon: tokens.muted,
            },
        }
    }

    /// Flat button style used by the rail, header and composer.
    pub fn flat_button(
        background: Color,
        foreground: Color,
    ) -> impl Fn(&Theme, button::Status) -> button::Style {
        move |_theme, _status| button::Style {
            background: Some(background.into()),
            text_color: foreground,
            border: iced::Border {
                radius: 8.0.into(),
                ..iced::Border::default()
            },
            ..button::Style::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_matches_tdesktop_fallback() {
        let tokens = ThemeTokens::default();
        assert_eq!(tokens.window_bg, color!(0x17, 0x21, 0x2b));
        assert_eq!(tokens.rail_bg, color!(0x0e, 0x16, 0x21));
        assert_eq!(tokens.out_bubble, color!(0x2b, 0x52, 0x78));
        assert_eq!(tokens.online, color!(0x4d, 0xcd, 0x5e));
        // Owner 7.5.3 night screenshots (docs/DESIGN.md slice 1).
        assert_eq!(tokens.rail_active, color!(0x25, 0x30, 0x3e));
        assert_eq!(tokens.search_bg, color!(0x20, 0x2b, 0x36));
        assert_eq!(tokens.dialog_active, color!(0x2b, 0x52, 0x78));
        assert_eq!(tokens.dialog_active, tokens.out_bubble);
        assert_eq!(tokens.msg_in_date, color!(0x6d, 0x7f, 0x8f));
        assert_eq!(tokens.msg_out_date, color!(0x7d, 0xa8, 0xd3));
        assert_eq!(tokens.date_pill_bg, color!(0x1b, 0x27, 0x34));
        // Day (day-blue) values from tools/generate-theme-tokens.ps1 -Day.
        let day = ThemeTokens::day();
        assert_eq!(day.window_bg, color!(0xff, 0xff, 0xff));
        assert_eq!(day.dialog_active, color!(0x41, 0x9f, 0xd9));
        assert_eq!(day.out_bubble, color!(0xde, 0xf1, 0xfd));
        assert_eq!(day.text, color!(0x00, 0x00, 0x00));
        // Bubble style builds for both tail sides.
        let _ = ThemeTokens::bubble(tokens.out_bubble, true, true);
        let _ = ThemeTokens::bubble(tokens.in_bubble, false, true);
        let _ = ThemeTokens::bubble(tokens.in_bubble, false, false);
        let _ = ThemeTokens::card(tokens.window_bg, tokens.divider);
    }
}
