//! Local text drafts stored independently from the Telegram session.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use tokio::io::AsyncWriteExt as _;

#[derive(Debug, Default)]
pub(super) struct Drafts {
    entries: BTreeMap<String, String>,
    dirty: bool,
}

pub(super) fn path() -> Result<PathBuf> {
    Ok(dirs::data_dir()
        .context("no app data directory")?
        .join("tg-rs")
        .join("drafts.json"))
}

impl Drafts {
    pub(super) async fn load(path: &Path) -> Result<Self> {
        match tokio::fs::read(path).await {
            Ok(bytes) => Ok(Self {
                entries: serde_json::from_slice(&bytes).context("decode drafts")?,
                dirty: false,
            }),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err).context("read drafts"),
        }
    }

    pub(super) fn text(&self, chat: &str) -> &str {
        self.entries.get(chat).map_or("", String::as_str)
    }

    pub(super) fn set(&mut self, chat: String, text: String) {
        if self.text(&chat) == text {
            return;
        }
        if text.is_empty() {
            self.entries.remove(&chat);
        } else {
            self.entries.insert(chat, text);
        }
        self.dirty = true;
    }

    pub(super) fn clear_if_unchanged(&mut self, chat: String, submitted: &str) {
        if self.text(&chat) == submitted {
            self.set(chat, String::new());
        }
    }

    pub(super) fn clear(&mut self) {
        // Also replace an unreadable previous file on logout.
        self.dirty = true;
        self.entries.clear();
    }

    pub(super) async fn save(&mut self, path: &Path) -> Result<()> {
        if self.dirty {
            replace_file(path, &serde_json::to_vec(&self.entries)?).await?;
            self.dirty = false;
        }
        Ok(())
    }
}

/// Publish complete JSON using a same-directory temporary file.
pub(super) async fn replace_file(path: &Path, contents: &[u8]) -> Result<()> {
    let directory = path.parent().context("app data directory missing")?;
    tokio::fs::create_dir_all(directory).await?;
    let temporary = path.with_extension(format!("{:016x}.tmp", rand::random::<u64>()));
    let mut options = tokio::fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    options.mode(0o600);

    let mut file = options
        .open(&temporary)
        .await
        .context("create temporary app data")?;
    let result = async {
        file.write_all(contents).await?;
        file.sync_all().await?;
        drop(file);
        tokio::fs::rename(&temporary, path).await
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(temporary).await;
    }
    result.context("replace app data")
}

#[cfg(test)]
mod tests {
    use super::Drafts;

    #[test]
    fn submitting_an_old_value_preserves_newer_edits() {
        let mut drafts = Drafts::default();
        drafts.set("42".into(), "before".into());
        drafts.set("42".into(), "after".into());
        drafts.clear_if_unchanged("42".into(), "before");
        assert_eq!(drafts.text("42"), "after");
        drafts.clear_if_unchanged("42".into(), "after");
        assert_eq!(drafts.text("42"), "");
    }

    #[tokio::test]
    async fn drafts_round_trip_by_peer_and_clear_atomically() -> anyhow::Result<()> {
        let directory =
            std::env::temp_dir().join(format!("tg-rs-drafts-{:016x}", rand::random::<u64>()));
        let path = directory.join("drafts.json");
        let mut drafts = Drafts::load(&path).await?;
        assert_eq!(drafts.text("-1000000000042"), "");
        drafts.set("-1000000000042".into(), "Привет 👋\n ".into());
        drafts.set("42".into(), "Other chat".into());
        drafts.save(&path).await?;

        let mut drafts = Drafts::load(&path).await?;
        assert_eq!(drafts.text("-1000000000042"), "Привет 👋\n ");
        assert_eq!(drafts.text("42"), "Other chat");
        drafts.set("42".into(), String::new());
        drafts.save(&path).await?;

        let drafts = Drafts::load(&path).await?;
        assert_eq!(drafts.text("42"), "");
        assert_eq!(drafts.text("-1000000000042"), "Привет 👋\n ");
        assert_eq!(
            tokio::fs::read_dir(&directory)
                .await?
                .next_entry()
                .await?
                .unwrap()
                .file_name(),
            "drafts.json"
        );
        tokio::fs::remove_file(path).await?;
        tokio::fs::remove_dir(directory).await?;
        Ok(())
    }
}
