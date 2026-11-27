//! Preferences and account settings actions handled by the application worker.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::UnboundedSender;

use crate::tg::downloader;
use crate::ui::AppEvent;

/// Local display preferences shared by the worker and the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Preferences {
    pub dark: bool,
    pub font_percent: i32,
    pub vim: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self::new(true, 100, true)
    }
}

impl Preferences {
    pub fn new(dark: bool, font_percent: i32, vim: bool) -> Self {
        Self {
            dark,
            font_percent: font_percent.clamp(80, 150),
            vim,
        }
    }

    fn parse(input: &str) -> Self {
        let mut preferences = Self::default();
        for (key, value) in input.lines().filter_map(|line| line.split_once('=')) {
            match key {
                "dark" => preferences.dark = value.parse().unwrap_or(preferences.dark),
                "font_percent" => {
                    preferences.font_percent = value
                        .parse::<i32>()
                        .map_or(preferences.font_percent, |value| value.clamp(80, 150))
                }
                "vim" => preferences.vim = value.parse().unwrap_or(preferences.vim),
                _ => {}
            }
        }
        preferences
    }

    pub(super) async fn load() -> Result<Self> {
        Self::load_from(&directory()?).await
    }

    async fn load_from(directory: &Path) -> Result<Self> {
        match tokio::fs::read(directory.join("preferences.json")).await {
            Ok(bytes) => {
                let saved: Self = serde_json::from_slice(&bytes).context("decode preferences")?;
                Ok(Self::new(saved.dark, saved.font_percent, saved.vim))
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                Self::load_legacy(directory).await
            }
            Err(err) => Err(err).context("read preferences"),
        }
    }

    async fn load_legacy(directory: &Path) -> Result<Self> {
        match tokio::fs::read_to_string(directory.join("preferences")).await {
            Ok(contents) => Ok(Self::parse(&contents)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err).context("read legacy preferences"),
        }
    }

    pub(super) async fn save(self) -> Result<()> {
        self.save_to(&directory()?).await
    }

    async fn save_to(self, directory: &Path) -> Result<()> {
        let path = directory.join("preferences.json");
        super::drafts::replace_file(&path, &serde_json::to_vec(&self)?).await
    }
}

fn directory() -> Result<PathBuf> {
    Ok(dirs::data_dir().context("no data dir")?.join("tg-rs"))
}

/// Measure disk usage for the Advanced page after opening or clearing it.
pub(super) async fn show_cache_size(events: &UnboundedSender<AppEvent>) {
    let size = downloader::media_cache_size().await.map_or_else(
        |_| "Unavailable".into(),
        |bytes| {
            if bytes == 0 {
                "0 B".into()
            } else if bytes < 1024 {
                format!("{bytes} B")
            } else if bytes < 1024 * 1024 {
                format!("{:.1} KiB", bytes as f64 / 1024.0)
            } else {
                format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
            }
        },
    );
    let _ = events.send(AppEvent::CacheSize(size));
}

#[cfg(test)]
mod tests {
    use super::Preferences;

    #[test]
    fn preferences_round_trip_and_validate_old_or_partial_files() {
        let preferences = Preferences::new(false, 130, false);
        assert_eq!(
            Preferences::parse("dark=false\nfont_percent=130\nvim=false"),
            preferences
        );
        assert_eq!(
            Preferences::parse("font_percent=400\nvim=bad"),
            Preferences::new(true, 150, true)
        );
        assert_eq!(
            Preferences::parse("font_percent=5\ndark=false"),
            Preferences::new(false, 80, true)
        );
    }

    #[tokio::test]
    async fn json_preserves_legacy_preferences_and_is_replaced_in_place() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("tg-rs-prefs-{:016x}", rand::random::<u64>()));
        tokio::fs::create_dir(&dir).await?;
        tokio::fs::write(
            dir.join("preferences"),
            "dark=false\nfont_percent=135\nvim=false\n",
        )
        .await?;
        let previous = Preferences::load_from(&dir).await?;
        assert_eq!(previous, Preferences::new(false, 135, false));
        previous.save_to(&dir).await?;
        let next = Preferences::new(true, 80, false);
        next.save_to(&dir).await?;
        assert_eq!(Preferences::load_from(&dir).await?, next);
        let saved = tokio::fs::read(dir.join("preferences.json")).await?;
        let value: serde_json::Value = serde_json::from_slice(&saved)?;
        assert_eq!(value["font_percent"], 80);
        tokio::fs::remove_file(dir.join("preferences.json")).await?;
        tokio::fs::remove_file(dir.join("preferences")).await?;
        tokio::fs::remove_dir(dir).await?;
        Ok(())
    }
}
