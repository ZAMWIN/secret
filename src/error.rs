//! Shared error types used at the application boundary.

use thiserror::Error;

/// Errors that can be produced by the application and protocol layers.
#[derive(Debug, Error)]
pub enum AppError {
    /// Wraps a grammers/Telegram failure message.
    #[error("telegram error: {0}")]
    Telegram(String),
    /// Wraps a configuration failure message.
    #[error("config error: {0}")]
    Config(String),
    /// Wraps an underlying I/O error.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[cfg(test)]
mod tests {
    use super::AppError;

    #[test]
    fn error_display_is_stable() {
        let err = AppError::Config("bad".into());
        assert_eq!(err.to_string(), "config error: bad");
    }
}
