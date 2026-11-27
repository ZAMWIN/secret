//! Offline performance fixture using the desktop Store and software-rendered window.

use std::rc::Rc;
use std::time::Instant;

use anyhow::{Context as _, Result};
use grammers_client::session::types::{PeerAuth, PeerRef};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PlatformError, WindowAdapter, WindowEvent};
use slint::{ComponentHandle as _, LogicalPosition, Model as _, PhysicalSize, Rgb8Pixel};

use super::AppState;
use crate::tg::{DialogInfo, PeerId};
use crate::ui::{self, AppEvent, AppWindow};

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

const DIALOGS: i64 = 1_000;
const MESSAGES: i32 = 10_000;

fn workload(state: &mut AppState, dialog_count: i64) -> Result<()> {
    for id in 1..=dialog_count {
        let id = PeerId::user(id).context("invalid fixture peer")?;
        let peer = PeerRef {
            id,
            auth: PeerAuth::default(),
        };
        state.merge_dialogs(vec![DialogInfo {
            title: format!("Fixture chat {}", crate::tg::client::chat_key(id)),
            unread_count: 0,
            preview: String::new(),
            date: String::new(),
            peer,
            read_outbox_max_id: 0,
            photo: None,
            is_pinned: false,
            is_archived: false,
            kind: Default::default(),
            muted: false,
            unread_mark: false,
        }]);
    }
    let peer = PeerId::user(1).context("invalid fixture chat")?;
    state.set_open(0, peer, Vec::new());
    for id in 1..=MESSAGES {
        let text =
            format!("Offline fixture message {id}. This sentence wraps when the pane is narrow.");
        let mut message = crate::tg::client::optimistic_message(&text, 0);
        message.id = id;
        state.apply_message(peer, &message);
    }
    Ok(())
}

#[cfg(windows)]
fn rss_mib() -> Result<f64> {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::GetCurrentProcess;

    let mut counters = PROCESS_MEMORY_COUNTERS::default();
    let size = std::mem::size_of_val(&counters) as u32;
    // SAFETY: the process pseudo-handle is valid, and counters has exactly size writable bytes.
    unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) }?;
    Ok(counters.WorkingSetSize as f64 / 1_048_576.0)
}

#[cfg(target_os = "linux")]
fn rss_mib() -> Result<f64> {
    let status = std::fs::read_to_string("/proc/self/status")?;
    let kib = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))
        .and_then(|value| value.split_whitespace().next())
        .context("RSS unavailable")?;
    Ok(kib.parse::<f64>()? / 1024.0)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn rss_mib() -> Result<f64> {
    anyhow::bail!("RSS measurement is available on Windows and Linux")
}

pub(crate) fn run(start: Instant) -> Result<()> {
    let adapter = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(adapter.clone())))?;
    let window = AppWindow::new()?;
    window.show()?;
    let size = PhysicalSize::new(960, 680);
    window.window().set_size(size);
    let mut pixels = vec![Rgb8Pixel::default(); (size.width * size.height) as usize];
    let mut draw = || {
        window.window().request_redraw();
        adapter.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, size.width as usize);
        });
        slint::platform::update_timers_and_animations();
    };
    draw();
    let startup = start.elapsed();
    let idle = rss_mib()?;

    let mut state = AppState::default();
    workload(&mut state, DIALOGS)?;
    ui::apply_event(
        &window.as_weak(),
        AppEvent::Dialogs(state.dialog_snapshot()),
    );
    window.set_screen(3);
    window.set_selected(0);
    window.set_feed_messages(ui::map_messages(state.messages()));
    window.set_feed_follow_end(true);
    draw();
    let mut scroll = Vec::with_capacity(64);
    for _ in 0..64 {
        let sample = Instant::now();
        window
            .window()
            .dispatch_event(WindowEvent::PointerScrolled {
                position: LogicalPosition::new(750.0, 250.0),
                delta_x: 0.0,
                delta_y: 75.0,
            });
        draw();
        scroll.push(sample.elapsed());
    }
    scroll.sort_unstable();
    println!("startup_ms={:.2} idle_rss_mib={idle:.2} loaded_rss_mib={:.2} scroll_p95_ms={:.2} scroll_max_ms={:.2}",
        startup.as_secs_f64() * 1000.0, rss_mib()?, scroll[60].as_secs_f64() * 1000.0, scroll[63].as_secs_f64() * 1000.0);
    println!(
        "dialogs={} messages_ingested={MESSAGES} messages_retained={} rendered_rows={}",
        state.dialogs.len(),
        state.messages().len(),
        window.get_feed_messages().row_count()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stress_bounds_store_and_keeps_latest_message() -> Result<()> {
        let mut state = AppState::default();
        workload(&mut state, DIALOGS + 30)?;
        assert_eq!(state.dialogs.len(), 1000);
        assert_eq!(state.messages().len(), 500);
        assert_eq!(
            state.messages().last().map(|message| message.id),
            Some(MESSAGES)
        );
        Ok(())
    }
}
