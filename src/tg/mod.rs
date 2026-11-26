//! Telegram protocol layer. Owns `grammers-client`. UI must never call
//! `grammers` directly — only through the high-level `TgClient`.

pub mod auth;
pub mod client;
pub mod updates;

#[cfg(test)]
mod tests {
    #[test]
    fn protocol_modules_are_compiled() {
        // No protocol code is implemented in the scaffold.
    }
}
