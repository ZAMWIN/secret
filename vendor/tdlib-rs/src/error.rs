// Copyright 2024 - developers of the `tdlib-rs` project.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

//! Typed TDLib error payloads (`{"@type":"error","code":…,"message":…}`).
//!
//! Generated typed functions already map a failure to `types::Error`; the
//! raw JSON paths ([`crate::execute`] and the internal request/response
//! observer) hand back a [`serde_json::Value`] instead. This module gives
//! those paths one pure classifier so callers do not re-implement the
//! shape check (lib-session-2, S4). Nothing here touches FFI, so it is
//! compiled for every feature combination.

use serde_json::Value;

/// A TDLib error payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TdError {
    /// TDLib error code (`406` for the account-mismatch case the client
    /// never shows, `429` for flood wait, `-1` for local decode failures).
    pub code: i32,
    /// Human-readable TDLib message.
    pub message: String,
}

impl TdError {
    /// Parse `response` as a TDLib error object. Returns `None` for any
    /// other `@type` (results, updates) and for a payload without one.
    pub fn from_value(response: &Value) -> Option<Self> {
        if response.get("@type").and_then(Value::as_str) != Some("error") {
            return None;
        }
        let code = response
            .get("code")
            .and_then(Value::as_i64)
            .and_then(|code| i32::try_from(code).ok())
            .unwrap_or(0);
        let message = response
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        Some(Self { code, message })
    }
}

impl std::fmt::Display for TdError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "TDLib error {}: {}", self.code, self.message)
    }
}

impl std::error::Error for TdError {}

/// Parse a TDLib error payload; see [`TdError::from_value`].
pub fn error_of(response: &Value) -> Option<TdError> {
    TdError::from_value(response)
}

/// `true` when `response` is not a TDLib error object. A missing `@type`
/// counts as "not an error", so an empty or partial payload is never
/// reported as a server failure.
pub fn is_ok(response: &Value) -> bool {
    error_of(response).is_none()
}

#[cfg(test)]
mod tests {
    use super::{TdError, error_of, is_ok};
    use serde_json::json;

    #[test]
    fn error_payloads_are_parsed() {
        let error = error_of(&json!({
            "@type": "error",
            "code": 429,
            "message": "Too Many Requests: retry after 7",
        }));
        assert_eq!(
            error,
            Some(TdError {
                code: 429,
                message: "Too Many Requests: retry after 7".to_owned(),
            })
        );
    }

    #[test]
    fn results_and_updates_are_not_errors() {
        assert!(is_ok(&json!({"@type": "ok"})));
        assert!(is_ok(&json!({"@type": "updateAuthorizationState"})));
        // No `@type` at all is not an error either.
        assert!(is_ok(&json!({})));
        assert_eq!(error_of(&json!({"@type": "text"})), None);
    }

    #[test]
    fn malformed_error_payloads_keep_the_error_type() {
        let error = error_of(&json!({"@type": "error"})).expect("still an error");
        assert_eq!(error.code, 0);
        assert_eq!(error.message, "");

        let huge = error_of(&json!({
            "@type": "error",
            "code": 9_000_000_000_i64,
            "message": 7,
        }))
        .expect("still an error");
        assert_eq!(huge.code, 0, "an out-of-range code is not truncated");
        assert_eq!(huge.message, "");
    }

    #[test]
    fn display_mentions_code_and_message() {
        let error = TdError {
            code: 406,
            message: "not acceptable".to_owned(),
        };
        assert_eq!(error.to_string(), "TDLib error 406: not acceptable");
    }
}
