//! Serialize TDLib cache scans and check the approximate file total between sweeps.

use super::{Delta, TgClient, Worker};
use std::sync::Arc;
use tokio::task::{JoinError, JoinSet};
use tokio::time::{Duration, Instant};

#[cfg(test)]
mod tests;

const STARTUP: Duration = Duration::from_secs(60);
const CHECK: Duration = Duration::from_secs(5 * 60);
const PERIOD: Duration = Duration::from_secs(6 * 3600);
// A full scan can leave recent or exempt files above the target.
const COOLDOWN: Duration = Duration::from_secs(3600);

pub(super) enum Outcome {
    Estimate(anyhow::Result<Option<i64>>),
    Optimized(anyhow::Result<i64>),
    Cleared(anyhow::Result<usize>),
}

#[derive(Default)]
pub(super) struct Maintenance {
    pub(super) jobs: JoinSet<Outcome>,
    pub(super) periodic: Option<Instant>,
    check: Option<Instant>,
    clear_requested: bool,
}

impl<C: TgClient> Worker<C> {
    pub(super) fn arm_storage(&mut self) {
        self.storage
            .periodic
            .get_or_insert_with(|| Instant::now() + STARTUP);
    }

    pub(super) fn request_clear(&mut self) {
        self.storage.clear_requested = true;
        self.storage_tick(Instant::now());
    }

    pub(super) fn storage_tick(&mut self, now: Instant) {
        if !self.storage.jobs.is_empty() {
            return;
        }
        if self.storage.clear_requested {
            let client = Arc::clone(&self.client);
            self.storage
                .jobs
                .spawn(async move { Outcome::Cleared(client.clear_cache().await) });
        } else if self.storage.periodic.is_some_and(|due| now >= due) {
            self.optimize(now, CHECK);
        } else if self.storage.check.is_some_and(|due| now >= due) {
            self.storage.check = Some(now + CHECK);
            let client = Arc::clone(&self.client);
            self.storage
                .jobs
                .spawn(async move { Outcome::Estimate(client.estimated_file_bytes().await) });
        }
    }

    fn optimize(&mut self, now: Instant, next_check: Duration) {
        self.storage.periodic = Some(now + PERIOD);
        self.storage.check = Some(now + next_check);
        let client = Arc::clone(&self.client);
        let limit = self.state.settings.storage_limit;
        self.storage
            .jobs
            .spawn(async move { Outcome::Optimized(client.optimize_storage(limit).await) });
    }

    pub(super) fn finish_storage(&mut self, outcome: Result<Outcome, JoinError>, now: Instant) {
        match outcome {
            Ok(Outcome::Cleared(result)) => {
                self.storage.clear_requested = false;
                match result {
                    Ok(count) => {
                        self.apply(Delta::CacheCleared);
                        self.apply(Delta::Toast(format!("Cache cleared: {count} files")));
                    }
                    Err(error) => self.report_error("Could not clear cache", &error),
                }
            }
            Ok(Outcome::Estimate(Ok(bytes))) => {
                if !self.storage.clear_requested
                    && bytes.is_some_and(|n| n >= self.state.settings.storage_limit.bytes())
                {
                    self.optimize(now, COOLDOWN);
                }
            }
            Ok(Outcome::Optimized(Ok(freed))) => {
                tracing::info!(freed_bytes = freed, "storage optimization finished");
            }
            Ok(Outcome::Estimate(Err(error)) | Outcome::Optimized(Err(error))) => {
                tracing::warn!(
                    class = crate::td_live::error_class(&error),
                    "storage maintenance failed"
                );
            }
            Err(_) => {
                if std::mem::take(&mut self.storage.clear_requested) {
                    self.apply(Delta::Toast("Could not clear cache".into()));
                }
                tracing::warn!("storage task stopped");
            }
        }
        if self.storage.clear_requested {
            self.storage_tick(now);
        }
    }
}
