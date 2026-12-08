//! Telegram protocol layer. Owns `grammers-client`. UI must never call
//! `grammers` directly — only through the high-level `TgClient`.

pub mod actions;
pub mod auth;
pub mod auth_session;
pub mod client;
pub mod downloader;
pub mod errors;
pub mod pixels;
pub mod profile;
pub mod search;
pub mod transport;
pub mod updates;

pub use grammers_client::client::DialogIter;
pub use grammers_client::session::types::{PeerId, PeerRef};
pub use grammers_client::Client;

pub use auth_session::{AuthSession, AuthStep};
pub use client::{DialogInfo, FolderInfo, MessageInfo};
pub use downloader::MediaKind;
pub use search::SearchHit;

#[cfg(test)]
mod tests {
    #[test]
    fn protocol_modules_are_compiled() {
        // No protocol code is implemented in the scaffold.
    }
}
