//! Application core for the Iced tg-rs client.
//!
//! One [`worker::Worker`] owns the [`state::State`]; the UI only observes
//! [`delta::Delta`] values and sends [`action::UserAction`] values back. All
//! automated tests run against [`mock::MockTg`] with no network or credentials.

pub mod action;
pub mod client;
pub mod delta;
pub mod emoji;
pub mod layout_config;
pub mod mock;
pub mod model;
pub mod paste;
pub mod persist;
pub mod proxy;
pub mod reads;
pub mod real;
pub mod search;
pub mod startup;
pub mod state;
pub mod td_live;
pub mod td_markup;
pub mod td_real;
pub mod text;
pub mod worker;

pub use action::UserAction;
pub use client::{LiveEvent, TgClient};
pub use delta::Delta;
pub use model::{AvatarTarget, Chat, ChatId, Folder, Message, MsgId};
pub use state::State;
pub use worker::Worker;

/// Opt-in timing seam (`TG_RS_PERF=1`) shared with the UI startup phases.
pub use tg_core::perf;

/// Pinned tdjson version the vendored tdlib-rs schema targets (ADR 0010
/// runtime gate in td-core). Re-exported for the About/diagnostics panel.
pub use td_core::PINNED_TDLIB_VERSION;
