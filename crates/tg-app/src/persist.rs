//! Atomically replaced JSON preferences and per-chat drafts.
//!
//! Nothing here touches the Telegram session. Files live in
//! `dirs::data_dir()/tg-rs/` and are written to a temporary path and moved
//! into place, so a crash cannot leave truncated JSON.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Window geometry with the tdesktop minimum enforced on load.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowGeometry {
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
    pub maximized: bool,
}

impl Default for WindowGeometry {
    fn default() -> Self {
        Self {
            width: 1100,
            height: 760,
            x: 80,
            y: 60,
            maximized: false,
        }
    }
}

impl WindowGeometry {
    /// Clamp to the supported minimum and never start maximized.
    pub fn sanitized(self) -> Self {
        Self {
            width: self.width.max(940),
            height: self.height.max(600),
            maximized: false,
            ..self
        }
    }
}

/// Persisted user preferences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preferences {
    pub font_percent: u16,
    pub send_by_enter: bool,
    /// Older preference files predate this switch and keep counters on.
    #[serde(default = "counters_on")]
    pub show_unread_count: bool,
    pub window: WindowGeometry,
}

fn counters_on() -> bool {
    true
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            font_percent: 100,
            send_by_enter: true,
            show_unread_count: true,
            window: WindowGeometry::default(),
        }
    }
}

impl Preferences {
    fn sanitized(mut self) -> Self {
        self.font_percent = self.font_percent.clamp(80, 150);
        self.window = self.window.sanitized();
        self
    }
}

/// Application data directory.
pub fn data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("tg-rs")
}

/// Load preferences from the real data directory.
pub fn load_preferences() -> Preferences {
    load_preferences_from(&data_dir())
}

/// Save preferences to the real data directory.
pub fn save_preferences(preferences: &Preferences) -> anyhow::Result<()> {
    save_preferences_from(&data_dir(), preferences)
}

/// Load all drafts from the real data directory.
pub fn load_drafts() -> BTreeMap<i64, String> {
    load_drafts_from(&data_dir())
}

/// Save all drafts to the real data directory.
pub fn save_drafts(drafts: &BTreeMap<i64, String>) -> anyhow::Result<()> {
    save_drafts_from(&data_dir(), drafts)
}

fn load_preferences_from(dir: &Path) -> Preferences {
    std::fs::read_to_string(dir.join("preferences.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Preferences>(&text).ok())
        .map(Preferences::sanitized)
        .unwrap_or_default()
}

fn save_preferences_from(dir: &Path, preferences: &Preferences) -> anyhow::Result<()> {
    let bytes = serde_json::to_vec_pretty(&preferences.clone().sanitized())?;
    atomic_write(dir, "preferences.json", &bytes)
}

fn load_drafts_from(dir: &Path) -> BTreeMap<i64, String> {
    std::fs::read_to_string(dir.join("drafts.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<BTreeMap<String, String>>(&text).ok())
        .map(|raw| {
            raw.into_iter()
                .filter_map(|(key, value)| key.parse::<i64>().ok().map(|id| (id, value)))
                .collect()
        })
        .unwrap_or_default()
}

fn save_drafts_from(dir: &Path, drafts: &BTreeMap<i64, String>) -> anyhow::Result<()> {
    let raw: BTreeMap<String, &str> = drafts
        .iter()
        .map(|(id, text)| (id.to_string(), text.as_str()))
        .collect();
    atomic_write(dir, "drafts.json", &serde_json::to_vec_pretty(&raw)?)
}

fn atomic_write(dir: &Path, name: &str, bytes: &[u8]) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    let target = dir.join(name);
    let token = rand::random::<u64>();
    let temporary = dir.join(format!(".{name}.{token:016x}.tmp"));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let replaced = written.and_then(|()| std::fs::rename(&temporary, target));
    if replaced.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    replaced?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!("tg-rs-persist-{label}-{}", std::process::id()))
    }

    #[test]
    fn preferences_round_trip_and_sanitize() {
        let dir = temp_dir("prefs");
        let preferences = Preferences {
            font_percent: 999,
            window: WindowGeometry {
                width: 100,
                ..WindowGeometry::default()
            },
            ..Preferences::default()
        };
        save_preferences_from(&dir, &preferences).expect("save");
        let loaded = load_preferences_from(&dir);
        assert_eq!(loaded.font_percent, 150);
        assert_eq!(loaded.window.width, 940);
        assert!(!loaded.window.maximized);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_legacy_preferences_file_keeps_unread_counters_on() {
        let dir = temp_dir("prefs-legacy");
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(
            dir.join("preferences.json"),
            r#"{"font_percent":120,"send_by_enter":false,"window":{"width":1000,"height":700,"x":0,"y":0,"maximized":false}}"#,
        )
        .expect("legacy file");
        let loaded = load_preferences_from(&dir);
        assert_eq!(loaded.font_percent, 120);
        assert!(!loaded.send_by_enter);
        assert!(loaded.show_unread_count);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn drafts_round_trip() {
        let dir = temp_dir("drafts");
        let mut drafts = BTreeMap::new();
        drafts.insert(10, "hello".into());
        save_drafts_from(&dir, &drafts).expect("save");
        assert_eq!(
            load_drafts_from(&dir).get(&10).map(String::as_str),
            Some("hello")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_second_save_replaces_the_previous_snapshot() {
        let dir = temp_dir("drafts-replace");
        let first = BTreeMap::from([(1, "sent text".to_owned()), (2, "keep".to_owned())]);
        let second = BTreeMap::from([(2, "keep".to_owned())]);
        save_drafts_from(&dir, &first).expect("first snapshot");
        save_drafts_from(&dir, &second).expect("replacement snapshot");
        assert_eq!(load_drafts_from(&dir), second);
        let _ = std::fs::remove_dir_all(dir);
    }
}
