//! Atomically replaced JSON preferences and per-chat drafts.
//!
//! Nothing here touches the Telegram session. Files live in
//! `dirs::data_dir()/tg-rs/` and are written to a temporary path and moved
//! into place, so a crash cannot leave truncated JSON.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const fn default_true() -> bool {
    true
}

/// Window geometry with the tdesktop minimum enforced on load.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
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
    #[must_use]
    pub fn sanitized(self) -> Self {
        Self {
            width: self.width.max(940),
            height: self.height.max(600),
            maximized: false,
            ..self
        }
    }
}

/// Current schema version of the preferences file.
const PREFERENCES_VERSION: u32 = 1;

/// Interface theme preference (dark night palette vs day-blue).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemePref {
    #[default]
    Dark,
    Light,
}

/// Renderer backend preference. `Auto` resolves to the measured
/// default (tiny-skia, see docs/adr/0011-renderer-backend.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RendererPref {
    #[default]
    Auto,
    Wgpu,
    TinySkia,
}

/// Preferred wgpu API. Keep this choice when using the software renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum GraphicsApi {
    #[default]
    Auto,
    Vulkan,
    Dx12,
    Gl,
}

/// Cap for `TDLib`'s managed files directory, enforced periodically by
/// `optimizeStorage` (docs/STORAGE.md). The 200 MiB figure in older
/// docs only ever bounded the frozen grammers cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum StorageLimit {
    #[serde(rename = "500mib")]
    MiB500,
    #[default]
    #[serde(rename = "1gib")]
    Gib1,
    #[serde(rename = "2gib")]
    Gib2,
    #[serde(rename = "5gib")]
    Gib5,
}

impl StorageLimit {
    #[must_use]
    pub const fn bytes(self) -> i64 {
        match self {
            Self::MiB500 => 500 * 1024 * 1024,
            Self::Gib1 => 1024 * 1024 * 1024,
            Self::Gib2 => 2 * 1024 * 1024 * 1024,
            Self::Gib5 => 5 * 1024 * 1024 * 1024,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::MiB500 => "500 MiB",
            Self::Gib1 => "1 GiB",
            Self::Gib2 => "2 GiB",
            Self::Gib5 => "5 GiB",
        }
    }

    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::MiB500 => Self::Gib1,
            Self::Gib1 => Self::Gib2,
            Self::Gib2 => Self::Gib5,
            Self::Gib5 => Self::MiB500,
        }
    }
}

/// Persisted user preferences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    /// Schema version; files written before versioning load as version 1.
    pub version: u32,
    pub font_percent: u16,
    pub send_by_enter: bool,
    /// Older preference files predate this switch and keep counters on.
    pub show_unread_count: bool,
    /// Older files predate these switches and keep the behaviors on.
    pub auto_download_media: bool,
    pub show_views: bool,
    pub show_sender_avatars: bool,
    /// Older files predate this and load as `Auto`.
    #[serde(default)]
    pub renderer: RendererPref,
    /// Older files use the platform's wgpu default.
    #[serde(default)]
    pub graphics_api: GraphicsApi,
    /// Older files predate this and load as `Gib1`.
    #[serde(default)]
    pub storage_limit: StorageLimit,
    #[serde(default)]
    pub proxy: crate::proxy::ProxySettings,
    #[serde(default)]
    pub test_proxy: crate::proxy::ProxySettings,
    /// Older files predate this and load as `Dark`.
    #[serde(default)]
    pub theme: ThemePref,
    /// Older files predate this and load as `true` (tray on).
    #[serde(default = "default_true")]
    pub show_tray_icon: bool,
    pub window: WindowGeometry,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            version: PREFERENCES_VERSION,
            font_percent: 100,
            send_by_enter: true,
            show_unread_count: true,
            auto_download_media: true,
            show_views: true,
            show_sender_avatars: true,
            renderer: RendererPref::default(),
            graphics_api: GraphicsApi::default(),
            storage_limit: StorageLimit::default(),
            proxy: Default::default(),
            test_proxy: Default::default(),
            theme: ThemePref::default(),
            show_tray_icon: true,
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
#[must_use]
pub fn data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("tg-rs")
}

/// Load preferences from the real data directory.
#[must_use]
pub fn load_preferences() -> Preferences {
    load_preferences_from(&data_dir())
}

/// Save preferences to the real data directory.
///
/// # Errors
/// Fails if serialization or atomic replacement of the preferences fails.
pub fn save_preferences(preferences: &Preferences) -> anyhow::Result<()> {
    save_preferences_from(&data_dir(), preferences)
}

/// Load all drafts from the real data directory.
#[must_use]
pub fn load_drafts() -> BTreeMap<i64, String> {
    load_drafts_from(&data_dir())
}

/// Save all drafts to the real data directory.
///
/// # Errors
/// Fails if serialization or atomic replacement of the draft snapshot fails.
pub fn save_drafts(drafts: &BTreeMap<i64, String>) -> anyhow::Result<()> {
    save_drafts_from(&data_dir(), drafts)
}

fn load_preferences_from(dir: &Path) -> Preferences {
    let path = dir.join("preferences.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Preferences::default();
    };
    if let Ok(preferences) = serde_json::from_str::<Preferences>(&text) {
        preferences.sanitized()
    } else {
        tracing::warn!("preferences file is unreadable; keeping it");
        keep_unreadable(&path);
        Preferences::default()
    }
}

/// Move an unreadable file aside instead of letting the next save overwrite it.
fn keep_unreadable(path: &Path) {
    let backup = path.with_extension("invalid");
    if std::fs::rename(path, &backup).is_err() {
        tracing::warn!("could not keep the unreadable file");
    }
}

fn save_preferences_from(dir: &Path, preferences: &Preferences) -> anyhow::Result<()> {
    let bytes = serde_json::to_vec_pretty(&preferences.clone().sanitized())?;
    atomic_write(dir, "preferences.json", &bytes)
}

/// Current schema version of the drafts file.
const DRAFTS_VERSION: u32 = 1;

/// Versioned wrapper around the per-chat draft map.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct DraftsFile {
    version: u32,
    drafts: BTreeMap<String, String>,
}

fn load_drafts_from(dir: &Path) -> BTreeMap<i64, String> {
    let path = dir.join("drafts.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return BTreeMap::new();
    };
    // Legacy files were a bare map; the versioned file has a `drafts` object.
    let raw = match serde_json::from_str::<BTreeMap<String, String>>(&text) {
        Ok(map) => map,
        Err(_) => {
            if let Ok(file) = serde_json::from_str::<DraftsFile>(&text) {
                file.drafts
            } else {
                tracing::warn!("drafts file is unreadable; keeping it");
                keep_unreadable(&path);
                return BTreeMap::new();
            }
        }
    };
    raw.into_iter()
        .filter_map(|(key, value)| key.parse::<i64>().ok().map(|id| (id, value)))
        .collect()
}

fn save_drafts_from(dir: &Path, drafts: &BTreeMap<i64, String>) -> anyhow::Result<()> {
    let file = DraftsFile {
        version: DRAFTS_VERSION,
        drafts: drafts
            .iter()
            .map(|(id, text)| (id.to_string(), text.clone()))
            .collect(),
    };
    atomic_write(dir, "drafts.json", &serde_json::to_vec_pretty(&file)?)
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
    fn graphics_api_survives_preference_rewrites() {
        let dir = temp_dir("graphics");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("preferences.json");
        std::fs::write(&path, r#"{"renderer":"wgpu","font_percent":120}"#).unwrap();
        let legacy = load_preferences_from(&dir);
        assert_eq!(legacy.renderer, RendererPref::Wgpu);
        assert_eq!(legacy.graphics_api, GraphicsApi::Auto);
        assert_eq!(legacy.font_percent, 120);
        for api in ["auto", "vulkan", "dx12", "gl"] {
            std::fs::write(
                &path,
                format!(r#"{{"renderer":"wgpu","graphics_api":"{api}"}}"#),
            )
            .unwrap();
            let preferences = load_preferences_from(&dir);
            assert_eq!(preferences.renderer, RendererPref::Wgpu);
            save_preferences_from(&dir, &preferences).unwrap();
            assert_eq!(load_preferences_from(&dir), preferences);
            let saved: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(saved["graphics_api"], api);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn preferences_round_trip_and_sanitize() {
        let dir = temp_dir("prefs");
        let preferences = Preferences {
            font_percent: 999,
            proxy: crate::proxy::ProxySettings {
                mode: crate::proxy::ProxyMode::Custom(12),
                auto_switch: true,
                ipv6: true,
            },
            window: WindowGeometry {
                width: 100,
                ..WindowGeometry::default()
            },
            ..Preferences::default()
        };
        save_preferences_from(&dir, &preferences).expect("save");
        let loaded = load_preferences_from(&dir);
        assert_eq!(loaded.font_percent, 150);
        assert_eq!(loaded.proxy, preferences.proxy);
        assert_eq!(loaded.test_proxy, crate::proxy::ProxySettings::default());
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
        // Newer switches default on for files that predate them.
        assert!(loaded.auto_download_media);
        assert!(loaded.show_views);
        assert!(loaded.show_sender_avatars);
        assert_eq!(loaded.renderer, RendererPref::Auto);
        assert_eq!(loaded.graphics_api, GraphicsApi::Auto);
        assert_eq!(loaded.storage_limit, StorageLimit::Gib1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_partial_preferences_file_uses_defaults() {
        let dir = temp_dir("prefs-partial");
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(
            dir.join("preferences.json"),
            r#"{"font_percent":120,"window":{"width":1000}}"#,
        )
        .expect("partial file");
        let loaded = load_preferences_from(&dir);
        assert_eq!(loaded.version, PREFERENCES_VERSION);
        assert_eq!(loaded.font_percent, 120);
        assert_eq!(loaded.window.width, 1_000);
        assert_eq!(loaded.window.height, WindowGeometry::default().height);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_unreadable_preferences_file_is_kept() {
        let dir = temp_dir("prefs-broken");
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("preferences.json"), b"{ not json").expect("broken file");

        let loaded = load_preferences_from(&dir);

        assert_eq!(loaded, Preferences::default());
        assert!(!dir.join("preferences.json").exists());
        assert!(dir.join("preferences.invalid").exists());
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
    fn a_legacy_draft_map_still_loads() {
        let dir = temp_dir("drafts-legacy");
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(
            dir.join("drafts.json"),
            r#"{"10":"hello","not-a-chat":"x"}"#,
        )
        .expect("legacy drafts");
        let loaded = load_drafts_from(&dir);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded.get(&10).map(String::as_str), Some("hello"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_unreadable_drafts_file_is_kept() {
        let dir = temp_dir("drafts-broken");
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("drafts.json"), b"not json").expect("broken drafts");

        assert!(load_drafts_from(&dir).is_empty());

        assert!(!dir.join("drafts.json").exists());
        assert!(dir.join("drafts.invalid").exists());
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
