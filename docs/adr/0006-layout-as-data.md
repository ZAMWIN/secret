# ADR 0006 — Layout as data, dark theme only

- Status: accepted, 2026-11-29.

## Context
The user wants Telegram Desktop's familiar layout by default and maximum
future customisation: panels on any side, movable rails, configurable widths.
The phase A UI must not ship a light theme or a visual layout editor.

## Options
1. Hard-code the rail/sidebar/chat arrangement in Rust.
2. Store geometry in `data_dir/tg-rs/config.toml` as a `LayoutConfig` with a
   panel order, a folder-rail side (left/top/right/bottom), widths and an
   archive flag; render from that data with one tdesktop default preset.
3. Ship a drag-and-drop layout editor now.

## Decision and trade-off
Option 2. Phase A reads the TOML at startup, falls back to the tdesktop preset
(60 px rail, 320 px sidebar clamped to 260–420, 56 px header, 52 px composer),
and provides no editor. `ThemeTokens` is one struct with dark values only.
Trade-off: customisation in phase A is manual file editing; this is explicitly
allowed by the mission and keeps the renderer simple and deterministic.
