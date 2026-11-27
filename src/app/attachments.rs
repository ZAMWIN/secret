//! Pick and upload one attachment off the application event loop.

use anyhow::Result;
use grammers_client::message::Message;
use tokio::sync::{mpsc::UnboundedSender, oneshot};
use tokio::task::JoinSet;

use crate::tg::actions::{self, UploadProgress};
use crate::tg::PeerId;
use crate::ui::AppEvent;

use super::AppState;

pub(super) struct AttachmentResult {
    pub(super) peer: PeerId,
    pub(super) message: Result<Option<Message>>,
}

#[derive(Default)]
pub(super) struct Attachments {
    pub(super) jobs: JoinSet<AttachmentResult>,
    cancel: Option<oneshot::Sender<()>>,
}

impl Attachments {
    pub(super) fn start(
        &mut self,
        state: &AppState,
        chat: &str,
        caption: String,
        events: &UnboundedSender<AppEvent>,
    ) {
        if !self.jobs.is_empty() {
            return;
        }
        let selected = state.selected().and_then(|index| state.dialog(index));
        let Some((client, dialog)) = state.client().zip(selected) else {
            return;
        };
        let peer = dialog.peer;
        if crate::tg::client::chat_key(peer.id) != chat {
            return;
        }
        let (cancel, receiver) = oneshot::channel();
        self.cancel = Some(cancel);
        let _ = events.send(AppEvent::AttachmentProgress {
            label: "Choose an attachment…".into(),
            cancel: false,
        });
        let events = events.clone();
        self.jobs.spawn(async move {
            let message = async {
                let path = tokio::task::spawn_blocking(|| {
                    rfd::FileDialog::new()
                        .add_filter("Images", &["png", "jpg", "jpeg", "webp", "gif"])
                        .add_filter("Documents", &["pdf", "txt", "doc", "docx"])
                        .pick_file()
                })
                .await?;
                let Some(path) = path else { return Ok(None) };
                let _ = events.send(AppEvent::AttachmentProgress {
                    label: "Uploading… 0%".into(),
                    cancel: true,
                });
                actions::send_file(&client, peer, &path, caption, receiver, |progress| {
                    let (label, cancel) = progress_label(progress);
                    let _ = events.send(AppEvent::AttachmentProgress { label, cancel });
                })
                .await
            }
            .await;
            AttachmentResult {
                peer: peer.id,
                message,
            }
        });
    }

    pub(super) fn cancel(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(());
        }
    }
}

fn progress_label(progress: UploadProgress) -> (String, bool) {
    match progress {
        UploadProgress::Reading(percent) => (format!("Uploading… {percent}%"), true),
        UploadProgress::Sending => ("Sending attachment…".into(), false),
    }
}

#[cfg(test)]
mod tests {
    use super::{progress_label, UploadProgress};

    #[test]
    fn only_uploading_bytes_is_cancellable() {
        assert!(progress_label(UploadProgress::Reading(99)).1);
        assert!(!progress_label(UploadProgress::Sending).1);
    }
}
