//! Iced shell for tg-rs.
//!
//! This crate renders immutable snapshots from `tg-app` and emits user
//! intents. It never calls grammers, performs network I/O or decodes files.

mod avatar;
pub mod composer;
mod console;
pub mod controls;
pub mod feed;
mod graphics;
pub mod icons;
mod links;
pub mod mem;
pub mod message;
mod message_menu;
mod proxy_link;
pub mod rail;
pub mod shell;
pub mod sidebar;
pub mod taskbar;
pub mod theme;
pub mod tray;
