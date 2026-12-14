//! Streaming attachment upload with progress and pre-send cancellation.

use std::path::Path;
use std::pin::Pin;
use std::task::{Context, Poll};

use anyhow::{Context as _, Result};
use grammers_client::media::Uploaded;
use grammers_client::Client;
use tokio::io::{AsyncRead, ReadBuf};

pub(super) async fn upload(
    client: &Client,
    path: &Path,
    progress: impl FnMut(i32) + Unpin,
) -> Result<Uploaded> {
    let file = tokio::fs::File::open(path)
        .await
        .context("open attachment")?;
    let size = usize::try_from(file.metadata().await?.len()).context("attachment is too large")?;
    let name = path
        .file_name()
        .context("attachment has no file name")?
        .to_string_lossy()
        .into_owned();
    let mut reader = UploadReader::new(file, size, progress);
    client
        .upload_stream(&mut reader, size, name)
        .await
        .context("upload attachment")
}

struct UploadReader<R, F> {
    reader: R,
    size: usize,
    read: usize,
    last: i32,
    progress: F,
}

impl<R, F> UploadReader<R, F> {
    const fn new(reader: R, size: usize, progress: F) -> Self {
        Self {
            reader,
            size,
            read: 0,
            last: 0,
            progress,
        }
    }
}

impl<R: AsyncRead + Unpin, F: FnMut(i32) + Unpin> AsyncRead for UploadReader<R, F> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buffer.filled().len();
        std::task::ready!(Pin::new(&mut self.reader).poll_read(cx, buffer))?;
        self.read = self.read.saturating_add(buffer.filled().len() - before);
        let percent = ((self.read as u128 * 100) / self.size.max(1) as u128).min(99) as i32;
        if percent > self.last {
            self.last = percent;
            (self.progress)(percent);
        }
        Poll::Ready(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use tokio::io::AsyncReadExt as _;

    #[tokio::test]
    async fn progress_is_monotonic_and_never_claims_server_acceptance() -> std::io::Result<()> {
        let mut progress = Vec::new();
        {
            let mut stream =
                super::UploadReader::new(Cursor::new(b"abcd"), 4, |percent| progress.push(percent));
            let mut bytes = [0; 2];
            stream.read_exact(&mut bytes).await?;
            assert_eq!(&bytes, b"ab");
            stream.read_exact(&mut bytes).await?;
            assert_eq!(&bytes, b"cd");
        }
        assert_eq!(progress, [50, 99]);
        Ok(())
    }
}
