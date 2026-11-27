//! Remote session invalidation and local removal after the sender pool closes.

use std::path::Path;
use std::time::Duration;

use crate::tg::transport::TgClient;
use anyhow::{Context as _, Result};

pub(super) async fn invalidate(transport: &impl TgClient) -> Result<()> {
    tokio::time::timeout(Duration::from_secs(5), transport.sign_out())
        .await
        .context("Telegram sign-out timed out")?
}

pub(super) async fn remove_local(path: &Path) -> Result<()> {
    match tokio::fs::remove_file(path).await {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).context("remove local session"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tg::transport::MockTg;

    #[tokio::test]
    async fn logout_with_mock_transport_also_removes_only_the_session() -> anyhow::Result<()> {
        let directory =
            std::env::temp_dir().join(format!("tg-rs-logout-{:016x}", rand::random::<u64>()));
        tokio::fs::create_dir(&directory).await?;
        let session = directory.join("fixture.sqlite");
        let preferences = directory.join("preferences.json");
        tokio::fs::write(&session, b"fixture session").await?;
        tokio::fs::write(&preferences, b"{}").await?;
        let (transport, _) = MockTg::new();
        invalidate(&transport).await?;
        assert_eq!(transport.sign_out_count(), 1);
        remove_local(&session).await?;
        remove_local(&session).await?;
        assert!(!session.exists());
        assert_eq!(tokio::fs::read(&preferences).await?, b"{}");
        tokio::fs::remove_file(preferences).await?;
        tokio::fs::remove_dir(directory).await?;
        Ok(())
    }
}
