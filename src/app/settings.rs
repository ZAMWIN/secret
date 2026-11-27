//! Preferences and account settings actions handled by the application worker.

use std::path::PathBuf;

use anyhow::{Context as _, Result};
use tokio::sync::mpsc::UnboundedSender;

use crate::tg::downloader;
use crate::ui::AppEvent;

/// Local display preferences shared by the worker and the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

    fn encode(self) -> String {
        format!(
            "dark={}\nfont_percent={}\nvim={}\n",
            self.dark, self.font_percent, self.vim
        )
    }

    pub(super) async fn load() -> Result<Self> {
        match tokio::fs::read_to_string(path()?).await {
            Ok(contents) => Ok(Self::parse(&contents)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err).context("read preferences"),
        }
    }

    pub(super) async fn save(self) -> Result<()> {
        let path = path()?;
        tokio::fs::create_dir_all(path.parent().context("preferences directory missing")?).await?;
        let temporary = path.with_extension(format!("{:016x}.tmp", rand::random::<u64>()));
        let result = async {
            tokio::fs::write(&temporary, self.encode()).await?;
            tokio::fs::rename(&temporary, path).await
        }
        .await;
        if result.is_err() {
            let _ = tokio::fs::remove_file(temporary).await;
        }
        result.context("save preferences")
    }
}

fn path() -> Result<PathBuf> {
    Ok(dirs::data_dir()
        .context("no data dir")?
        .join("tg-rs")
        .join("preferences"))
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
        assert_eq!(Preferences::parse(&preferences.encode()), preferences);
        assert_eq!(
            Preferences::parse("font_percent=400\nvim=bad"),
            Preferences::new(true, 150, true)
        );
        assert_eq!(
            Preferences::parse("font_percent=5\ndark=false"),
            Preferences::new(false, 80, true)
        );
    }
}
