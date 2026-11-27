//! Coordinates file publication within this process, including concurrent cache hits.

use std::collections::hash_map::DefaultHasher;
use std::future::Future;
use std::hash::{Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

use anyhow::{Context as _, Result};
use tokio::sync::{Mutex, RwLock};

use super::DOWNLOAD_LIMIT;

// Fixed stripes avoid an ever-growing table of locks for previously seen files.
static FILE_LOCKS: OnceLock<[Mutex<()>; 64]> = OnceLock::new();
static CACHE_ACCESS: RwLock<()> = RwLock::const_new(());
static PUBLICATION: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub(super) const DISK_LIMIT: u64 = 200 * 1024 * 1024;

struct Temporary(PathBuf);

impl Drop for Temporary {
    fn drop(&mut self) {
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let path = std::mem::take(&mut self.0);
            runtime.spawn_blocking(move || {
                let _ = std::fs::remove_file(path);
            });
        }
    }
}

pub(super) fn hit(path: &Path) -> bool {
    if let Ok(file) = std::fs::File::open(path) {
        if file
            .metadata()
            .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
        {
            // A failed timestamp update still leaves the file readable.
            if let Ok(writer) = std::fs::OpenOptions::new().write(true).open(path) {
                let _ = writer.set_modified(SystemTime::now());
            }
            return true;
        }
    }
    false
}

fn publish(source: &Path, target: &Path, limit: u64) -> Result<()> {
    let _guard = PUBLICATION
        .lock()
        .map_err(|_| anyhow::anyhow!("media publication lock poisoned"))?;
    let bytes = source.metadata()?.len();
    anyhow::ensure!(
        (1..=limit).contains(&bytes),
        "download size exceeds the cache limit or is empty"
    );
    let dir = target.parent().context("cache path has no parent")?;
    let mut total = bytes;
    let mut files = Vec::new();
    for entry in dir.read_dir()? {
        let entry = entry?;
        let path = entry.path();
        if path == target
            || path.extension().is_some_and(|ext| ext == "part")
            || !entry.file_type()?.is_file()
        {
            continue;
        }
        let metadata = entry.metadata()?;
        total = total.saturating_add(metadata.len());
        files.push((
            metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            path,
            metadata.len(),
        ));
    }
    files.sort_unstable();
    for (_, path, size) in files {
        if total <= limit {
            break;
        }
        std::fs::remove_file(path).context("evict media cache entry")?;
        total -= size;
    }
    std::fs::rename(source, target).context("publish cached file")
}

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
    populate_bounded(path, DISK_LIMIT, download).await
}

async fn populate_bounded<F, Download>(path: &Path, limit: u64, download: F) -> Result<()>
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
    let temporary = Temporary(PathBuf::from(name));
    if let Err(err) = download(temporary.0.clone()).await {
        let _ = tokio::fs::remove_file(&temporary.0).await;
        return Err(err);
    }
    // Move the temporary and guard into the blocking job so cancellation
    // cannot remove the source while it is being renamed.
    let target = path.to_owned();
    tokio::task::spawn_blocking(move || {
        let _access = access;
        let result = publish(&temporary.0, &target, limit);
        drop(temporary);
        result
    })
    .await?
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{clear, populate};

    #[tokio::test]
    async fn publication_evicts_the_least_recently_used_complete_file() -> anyhow::Result<()> {
        use std::time::{Duration, SystemTime};

        let dir = std::env::temp_dir().join(format!("tg-rs-lru-{}", rand::random::<u64>()));
        tokio::fs::create_dir(&dir).await?;
        let hot = dir.join("hot.jpg");
        let cold = dir.join("cold.jpg");
        tokio::fs::write(&hot, b"1234").await?;
        tokio::fs::write(&cold, b"1234").await?;
        std::fs::OpenOptions::new()
            .write(true)
            .open(&hot)?
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(20))?;
        std::fs::OpenOptions::new()
            .write(true)
            .open(&cold)?
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(10))?;
        let target = dir.join("new.jpg");
        super::populate_bounded(&target, 8, |temporary| async move {
            tokio::fs::write(temporary, b"5678").await?;
            Ok(())
        })
        .await?;
        assert!(hot.is_file());
        assert!(!cold.exists());
        assert_eq!(tokio::fs::read(target).await?, b"5678");
        clear(&dir).await?;
        tokio::fs::remove_dir(dir).await?;
        Ok(())
    }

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
