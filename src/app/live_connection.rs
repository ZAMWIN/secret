//! Background update streaming and reconnect. Only the worker installs a session.

use anyhow::{ensure, Context as _, Result};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

use crate::tg::transport::RealTg;
use crate::tg::updates::{LiveEvent, RECONNECT_DELAY};
use crate::tg::{AuthSession, AuthStep};

use super::WorkerContext;

#[derive(Default)]
pub(super) struct LiveConnection {
    pub(super) stream: JoinSet<Result<()>>,
    pub(super) reconnect: JoinSet<Result<AuthSession>>,
}

impl LiveConnection {
    pub(super) async fn start(
        &mut self,
        session: &AuthSession,
        live: &mpsc::Sender<LiveEvent>,
    ) -> Result<()> {
        if self.stream.is_empty() {
            let receiver = session
                .take_updates()
                .await
                .context("update receiver already taken")?;
            self.stream
                .spawn(RealTg::new(session.client()).stream(receiver, live.clone()));
        }
        Ok(())
    }

    pub(super) fn retry(&mut self, context: &WorkerContext) {
        if self.reconnect.is_empty() {
            let context = context.clone();
            self.reconnect.spawn(async move {
                tokio::time::sleep(RECONNECT_DELAY).await;
                let session =
                    AuthSession::connect(context.api_id, &context.api_hash, &context.session_path)
                        .await?;
                ensure!(
                    session.current_step().await == Some(AuthStep::LoggedIn),
                    "session is no longer authorized"
                );
                Ok(session)
            });
        }
    }

    pub(super) async fn stop(&mut self) {
        self.stream.shutdown().await;
        self.reconnect.shutdown().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn stopping_connection_cancels_an_inflight_job() {
        let mut connection = LiveConnection::default();
        let (done, dropped) = tokio::sync::oneshot::channel::<()>();
        connection.reconnect.spawn(async move {
            let _done = done;
            std::future::pending().await
        });
        connection.stop().await;
        assert!(dropped.await.is_err());
        assert!(connection.reconnect.is_empty());
    }
}
