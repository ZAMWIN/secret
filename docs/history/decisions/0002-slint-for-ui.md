# 0002 — Slint for UI

Date: 2026-11-26. Status: accepted.

Use Slint for the native desktop UI; do not switch to Tauri, Electron or egui.

- Native rendering with low memory use fits the project goal.
- Declarative UI descriptions integrate with Rust state snapshots.
- The UI layer stays synchronous: it only renders snapshots and emits actions.
- License is GPL-3 for open source; revisit before any commercial use.
