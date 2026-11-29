//! Intent messages emitted by the Iced shell. The worker drains these before
//! live protocol events, so a click is never starved by an update burst.

use crate::model::{ChatId, MsgId};

/// Everything the UI can ask the single writer to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserAction {
    /// Load folders, dialogs and the first conversation at startup.
    Bootstrap,
    SelectChat(ChatId),
    SelectFolder(i64),
    SetQuery(String),
    Send {
        text: String,
        reply_to: Option<MsgId>,
    },
    Edit {
        id: MsgId,
        text: String,
    },
    Delete {
        id: MsgId,
        revoke: bool,
    },
    Reply(MsgId),
    CancelReply,
    Forward {
        ids: Vec<MsgId>,
        to: ChatId,
    },
    Copy(MsgId),
    Pin {
        chat: ChatId,
        pin: bool,
    },
    Archive {
        chat: ChatId,
        archive: bool,
    },
    MarkRead {
        chat: ChatId,
        id: MsgId,
    },
    LoadOlder(ChatId),
    JumpTo(MsgId),
    BeginEdit(MsgId),
    EditLast,
    CancelEdit,
    ToggleEmoji,
    InsertEmoji(String),
    SetDraft(String),
    SetTyping,
    OpenProfile(ChatId),
    CloseProfile,
    OpenSettings,
    CloseSettings,
    SetFontPercent(u16),
    ClearCache,
    Logout,
    LoginPhone(String),
    LoginCode(String),
    LoginPassword(String),
    Retry(MsgId),
    DismissFailed(MsgId),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_are_comparable_for_queue_tests() {
        assert_eq!(UserAction::Reply(7), UserAction::Reply(7));
        assert_ne!(UserAction::Reply(7), UserAction::CancelReply);
    }
}
