//! Coordinates file publication within this process, including concurrent cache hits.

use std::collections::hash_map::DefaultHasher;
use std::future::Future;
use std::hash::{Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{Context as _, Result};
use tokio::sync::{Mutex, RwLock};

use super::DOWNLOAD_LIMIT;

// Fixed stripes avoid an ever-growing table of locks for previously seen files.
static FILE_LOCKS: OnceLock<[Mutex<()>; 64]> = OnceLock::new();
static CACHE_ACCESS: RwLock<()> = RwLock::const_new(());

/// Clear only regular files; serialize against cache publication.
pub(super) async fn clear(dir: &Path) -> Result<usize> {
    let _exclusive = CACHE_ACCESS.write().await;
    let mut entries = match tokio::fs::read_dir(dir).await {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(err) => return Err(err.into()),
    };
    let mut removed = 0;
    while let Some(entry) = entries.next_entry().await? {
        if entry.file_type().await?.is_file() {
            tokio::fs::remove_file(entry.path()).await?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// Recheck the final file under its lock, then publish only a complete download.
pub(super) async fn populate<F, Download>(path: &Path, download: F) -> Result<()>
where
    F: FnOnce(PathBuf) -> Download,
    Download: Future<Output = Result<()>>,
{
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    let locks = FILE_LOCKS.get_or_init(|| std::array::from_fn(|_| Mutex::new(())));
    let _file = locks[hasher.finish() as usize % locks.len()].lock().await;
    let _permit = DOWNLOAD_LIMIT
        .acquire()
        .await
        .context("media download limit closed")?;
    let access = CACHE_ACCESS.read().await;
    if tokio::fs::metadata(path)
        .await
        .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
    {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .context("create cache directory")?;
    }
    // An aborted filesystem operation can still finish on Tokio's blocking pool.
    // Give each attempt its own file so a retry never writes to the same inode.
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".{:016x}.part", rand::random::<u64>()));
    let temporary = PathBuf::from(name);
    let result = async {
        download(temporary.clone()).await?;
        anyhow::ensure!(
            tokio::fs::metadata(&temporary).await?.len() > 0,
            "empty download"
        );
        // Keep the guard inside the filesystem job even if its caller is cancelled.
        let source = temporary.clone();
        let target = path.to_owned();
        tokio::task::spawn_blocking(move || {
            let _access = access;
            std::fs::rename(source, target).context("publish cached file")
        })
        .await?
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&temporary).await;
    }
    result
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{clear, populate};

    #[tokio::test]
    async fn concurrent_misses_publish_once_and_failed_download_can_be_retried(
    ) -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("tg-rs-race-{}", rand::random::<u64>()));
        let path = dir.join("photo.jpg");
        let calls = AtomicUsize::new(0);
        let write = |temporary| async {
            calls.fetch_add(1, Ordering::Relaxed);
            tokio::fs::write(temporary, b"complete").await?;
            Ok(())
        };
        let failure = populate(&path, |temporary| async {
            tokio::fs::write(temporary, b"partial").await?;
            anyhow::bail!("interrupted");
        })
        .await;
        assert!(failure.is_err());
        assert!(!path.exists());
        assert!(tokio::fs::read_dir(&dir)
            .await?
            .next_entry()
            .await?
            .is_none());
        tokio::try_join!(populate(&path, write), populate(&path, write))?;
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert_eq!(tokio::fs::read(&path).await?, b"complete");
        assert_eq!(clear(&dir).await?, 1);
        assert!(!path.exists());
        tokio::fs::remove_dir(dir).await?;
        Ok(())
    }
}
