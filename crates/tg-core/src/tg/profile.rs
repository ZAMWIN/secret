//! Telegram peer profile and privacy-preserving presence labels.

use anyhow::{Context as _, Result};
use grammers_client::peer::Peer;
use grammers_client::session::types::PeerRef;
use grammers_client::tl::enums::UserStatus;
use grammers_client::Client;

use super::client::{chat_key, load_avatar};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Unknown,
    OnlineUntil(i32),
    Offline,
    Recently,
    LastWeek,
    LastMonth,
}

impl From<&UserStatus> for Presence {
    fn from(status: &UserStatus) -> Self {
        match status {
            UserStatus::Empty => Self::Unknown,
            UserStatus::Online(status) => Self::OnlineUntil(status.expires),
            UserStatus::Offline(_) => Self::Offline,
            UserStatus::Recently(_) => Self::Recently,
            UserStatus::LastWeek(_) => Self::LastWeek,
            UserStatus::LastMonth(_) => Self::LastMonth,
        }
    }
}

impl Presence {
    #[must_use]
    pub fn label(self, now: i64) -> &'static str {
        match self {
            Self::Unknown => "",
            Self::OnlineUntil(expiry) if i64::from(expiry) > now => "online",
            Self::OnlineUntil(_) | Self::Offline => "offline",
            Self::Recently => "last seen recently",
            Self::LastWeek => "last seen within a week",
            Self::LastMonth => "last seen within a month",
        }
    }
}

pub struct PeerProfile {
    pub name: String,
    pub username: String,
    pub id: String,
    pub photo: Option<super::pixels::Pixels>,
    pub presence: Presence,
}

impl std::fmt::Debug for PeerProfile {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PeerProfile")
            .finish_non_exhaustive()
    }
}

///
/// # Errors
/// Returns the error from fetching the peer profile.
pub async fn get(client: &Client, reference: PeerRef) -> Result<PeerProfile> {
    let peer = client
        .resolve_peer(reference)
        .await
        .context("fetch peer profile")?;
    let id = peer.id();
    let presence = match &peer {
        Peer::User(user) => Presence::from(user.status()),
        _ => Presence::Unknown,
    };
    Ok(PeerProfile {
        name: peer.name().unwrap_or_default().to_owned(),
        username: peer.username().unwrap_or_default().to_owned(),
        id: chat_key(id),
        photo: load_avatar(client, &peer, id).await,
        presence,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use grammers_client::tl::types;

    #[test]
    fn hidden_presence_stays_hidden_and_online_presence_expires() {
        assert_eq!(Presence::from(&UserStatus::Empty).label(101), "");
        let online = Presence::from(&UserStatus::Online(types::UserStatusOnline {
            expires: 101,
        }));
        assert_eq!(online.label(100), "online");
        assert_eq!(online.label(101), "offline");
    }
}
