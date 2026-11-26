//! Application layer: owns `AppState` and wires protocol and UI channels.

use anyhow::Result;

/// Application entry point. Wires protocol layer and UI layer together.
/// Owns `AppState`, drives the event loop.
pub async fn run() -> Result<()> {
    // TODO: create TgClient, spawn the UI task, drive the mpsc event loop.
    todo!("app::run")
}

#[cfg(test)]
mod tests {
    #[test]
    fn module_is_compiled() {
        // The skeleton is intentionally inert until the event loop exists.
    }
}
