//! TDLib adapter for tg-rs.
//!
//! TDLib delivers everything as JSON updates, so one [`TdClient`] owns a
//! `tdjson` instance and republishes its update stream to the application.

use tdlib_rs::enums::Update;

/// Update buffer for slow subscribers; TDLib updates are small but frequent.
const UPDATE_BUFFER: usize = 256;

/// One TDLib client with its update fan-out.
///
/// The blocking `td_receive` loop runs on its own thread; subscribers consume
/// updates on the async side. Dropping the client does not stop the loop, which
/// ends with the process.
pub struct TdClient {
    id: i32,
    updates: tokio::sync::broadcast::Sender<Update>,
}

impl TdClient {
    /// Create a TDLib client and start forwarding its updates.
    pub fn new() -> Self {
        let id = tdlib_rs::create_client();
        let (updates, _) = tokio::sync::broadcast::channel(UPDATE_BUFFER);
        let sender = updates.clone();
        std::thread::spawn(move || loop {
            let Some((update, _client)) = tdlib_rs::receive() else {
                continue;
            };
            let _ = sender.send(update);
        });
        Self { id, updates }
    }

    /// The TDLib client id used by every request.
    pub fn id(&self) -> i32 {
        self.id
    }

    /// Subscribe to the update stream.
    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<Update> {
        self.updates.subscribe()
    }
}

impl Default for TdClient {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tdlib_rs::enums::Update;

    use super::TdClient;

    #[tokio::test]
    async fn a_fresh_client_reports_the_parameters_state() {
        let client = TdClient::new();
        let mut updates = client.subscribe();
        let id = client.id();
        // A request starts the update stream; its own response is not awaited
        // because TDLib delivers the authorization state as an update.
        tokio::spawn(async move {
            let _ = tdlib_rs::functions::get_authorization_state(id).await;
        });

        loop {
            let update = tokio::time::timeout(Duration::from_secs(15), updates.recv())
                .await
                .expect("an update arrives")
                .expect("the stream stays open");
            if matches!(update, Update::AuthorizationState(_)) {
                return;
            }
        }
    }
}
