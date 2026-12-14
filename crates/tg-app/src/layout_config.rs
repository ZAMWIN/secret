//! "Layout as data": panel sides and sizes live in TOML, not in Rust.
//!
//! The default preset reproduces Telegram Desktop's dark layout: a 72 px
//! folder rail on the left (`windowFiltersWidth`), a 320 px dialog list (260–420 px when resized),
//! a flexible chat pane, a 56 px header and a 52 px composer.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Edge of the window a rail can occupy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    #[default]
    Left,
    Top,
    Right,
    Bottom,
}

/// All editable geometry for the shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutConfig {
    pub rail_side: Side,
    pub rail_width: u16,
    pub sidebar_width: u16,
    pub sidebar_min: u16,
    pub sidebar_max: u16,
    pub header_height: u16,
    pub composer_min_height: u16,
    pub archive_in_rail: bool,
    pub panel_order: Vec<String>,
}

impl Default for LayoutConfig {
    fn default() -> Self {
        Self {
            rail_side: Side::Left,
            rail_width: 72,
            sidebar_width: 320,
            sidebar_min: 260,
            sidebar_max: 420,
            header_height: 56,
            composer_min_height: 52,
            archive_in_rail: true,
            panel_order: vec!["rail".into(), "sidebar".into(), "chat".into()],
        }
    }
}

impl LayoutConfig {
    /// Read a config file, falling back to the tdesktop preset on any error.
    #[must_use]
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| toml::from_str::<Self>(&text).ok())
            .unwrap_or_default()
    }

    /// Serialize back to TOML for manual editing and persistence.
    #[must_use]
    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_default()
    }

    /// Clamp a user-resized sidebar width to the configured bounds.
    #[must_use]
    pub fn clamp_sidebar(&self, width: u16) -> u16 {
        width.clamp(self.sidebar_min, self.sidebar_max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_tdesktop() {
        let config = LayoutConfig::default();
        assert_eq!(config.rail_width, 72);
        assert_eq!(config.sidebar_width, 320);
        assert_eq!(config.header_height, 56);
        assert_eq!(config.rail_side, Side::Left);
    }

    #[test]
    fn toml_round_trip_and_clamp() {
        let config = LayoutConfig {
            rail_side: Side::Bottom,
            ..LayoutConfig::default()
        };
        let parsed: LayoutConfig = toml::from_str(&config.to_toml()).expect("valid toml");
        assert_eq!(parsed.rail_side, Side::Bottom);
        assert_eq!(config.clamp_sidebar(10), 260);
        assert_eq!(config.clamp_sidebar(999), 420);
    }

    #[test]
    fn missing_file_uses_default() {
        assert_eq!(
            LayoutConfig::load(Path::new("no-such-layout.toml")),
            LayoutConfig::default()
        );
    }
}
