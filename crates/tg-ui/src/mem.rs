//! Offline `--mem-report` workload for the Iced client.
//!
//! No window is opened and no Telegram client is created. The fixture ingests
//! 1,000 dialogs and 10,000 messages into the app `State`, runs a bounded
//! scroll simulation and prints working-set measurements. The Windows code
//! uses `K32GetProcessMemoryInfo`. Other Windows-gated `unsafe` lives in
//! `links.rs` and `taskbar.rs`, each block carrying its `// SAFETY:` note
//! (see the inventory in `docs/AUDIT.md`).

use std::time::Instant;

use tg_app::delta::Delta;
use tg_app::model::{Chat, ChatKind, Message, Preview, SendState};
use tg_app::State;

/// Working set in bytes, or zero where the platform API is unavailable.
#[must_use]
pub fn working_set_bytes() -> u64 {
    #[cfg(windows)]
    {
        use windows::Win32::System::ProcessStatus::{
            K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
        };
        use windows::Win32::System::Threading::GetCurrentProcess;

        let mut counters = PROCESS_MEMORY_COUNTERS::default();
        let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        // SAFETY: the handle is the current pseudo-handle and the counter
        // struct is valid for the lifetime of this call.
        let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &raw mut counters, size) };
        if ok.as_bool() {
            counters.WorkingSetSize as u64
        } else {
            0
        }
    }
    #[cfg(not(windows))]
    {
        0
    }
}

fn fixture_chat(id: i64) -> Chat {
    Chat {
        id,
        title: format!("Fixture {id}"),
        kind: ChatKind::Private,
        private_user_id: None,
        is_contact: false,
        is_bot: false,
        initials: "F".into(),
        color: 0x52_88_c1,
        avatar: None,
        preview: Preview::Text("fixture".into()),
        preview_outgoing: false,
        preview_read: false,
        verified: false,
        date: chrono::Utc::now().timestamp() - id * 60,
        unread: 0,
        pinned: false,
        order: 0,
        muted: false,
        archived: false,
        unread_mark: false,
        online: false,
        draft: String::new(),
        folders: vec![0],
        server_folders: Vec::new(),
        has_photo: true,
    }
}

fn fixture_message(id: i64, chat_id: i64) -> Message {
    Message {
        id,
        chat_id,
        sender_id: 1,
        sender_name: "Fixture".into(),
        sender_color: 0x6a_b3_f3,
        text: format!("message {id} with enough words to exercise wrapping"),
        rich_text: None,
        detail: None,
        date: chrono::Utc::now().timestamp() - id * 60,
        outgoing: false,
        state: SendState::Sent,
        reply: None,
        media: None,
        media_dimensions: None,
        media_path: None,
        media_image: None,
        edited: false,
        reactions: Vec::new(),
        random_id: 0,
        views: 0,
        media_duration: 0,
        author_signature: String::new(),
    }
}

/// Run the workload and print a short report.
///
/// # Errors
/// Fails if the sample data cannot be prepared.
pub fn run() -> anyhow::Result<()> {
    let idle = working_set_bytes();
    let start = Instant::now();
    let mut state = State::with_history_cap(usize::MAX);
    let chats: Vec<Chat> = (1..=1_000).map(fixture_chat).collect();
    state.apply(Delta::Chats(chats));
    state.apply(Delta::Selected(Some(1)));
    let messages: Vec<Message> = (1..=10_000).map(|id| fixture_message(id, 1)).collect();
    state.apply(Delta::Messages {
        chat_id: 1,
        messages,
        prepend: false,
    });
    let loaded = start.elapsed();

    let scroll_start = Instant::now();
    let mut worst = 0u128;
    for batch in state.open_messages().chunks(100) {
        let tick = Instant::now();
        for message in batch {
            let _ = layout_core::wrap_text(&message.text, 456, |s| {
                u32::try_from(s.chars().count()).unwrap_or(u32::MAX)
            });
        }
        worst = worst.max(tick.elapsed().as_millis());
    }
    let scroll = scroll_start.elapsed();

    println!("startup_to_dialogs_ms={}", loaded.as_millis());
    println!(
        "idle_working_set_mib={:.2}",
        idle as f64 / (1024.0 * 1024.0)
    );
    println!(
        "loaded_working_set_mib={:.2}",
        working_set_bytes() as f64 / (1024.0 * 1024.0)
    );
    println!("scroll_total_ms={}", scroll.as_millis());
    println!("worst_100_row_batch_ms={worst}");
    println!("retained_messages={}", state.open_messages().len());
    println!("retained_dialogs={}", state.chats.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixtures_build_expected_counts() {
        let mut state = State::with_history_cap(usize::MAX);
        state.apply(Delta::Chats((1..=1_000).map(fixture_chat).collect()));
        state.apply(Delta::Selected(Some(1)));
        state.apply(Delta::Messages {
            chat_id: 1,
            messages: (1..=10_000).map(|id| fixture_message(id, 1)).collect(),
            prepend: false,
        });
        assert_eq!(state.chats.len(), 1_000);
        assert_eq!(state.open_messages().len(), 10_000);
    }
}
