//! High-level wrapper around `grammers-client`.
//! Exposes async methods: dialogs(), history(), send_text().

/// Facade over grammers-client; the UI never calls grammers directly.
pub struct TgClient;

impl TgClient {
    /// List dialogs (not implemented yet).
    pub async fn dialogs(&self) -> anyhow::Result<()> {
        todo!("tg::client::dialogs")
    }

    /// Load message history for a chat (not implemented yet).
    pub async fn history(&self, _chat_id: i64, _limit: i32) -> anyhow::Result<()> {
        todo!("tg::client::history")
    }

    /// Send a plain-text message (not implemented yet).
    pub async fn send_text(&self, _chat_id: i64, _text: &str) -> anyhow::Result<()> {
        todo!("tg::client::send_text")
    }
}

#[cfg(test)]
mod tests {
    use super::TgClient;

    #[test]
    fn client_can_be_constructed() {
        let _client = TgClient;
    }
}
