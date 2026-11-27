//! Single-owner application worker for the feature-gated client.

mod event_loop;
mod store;

pub use event_loop::{event_loop, UserAction};
pub use store::{Delta, Message, MessageKey, SendState, Store};

#[cfg(test)]
mod tests;
