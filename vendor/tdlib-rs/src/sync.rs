// Copyright 2024 - developers of the `tdlib-rs` project.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

//! Typed wrappers over the synchronous TDLib requests (`td_execute`).
//!
//! TDLib documents a small set of methods as callable synchronously; they
//! answer immediately, from any thread, without a client id and without
//! the `@extra` observer. The generated `functions` module is async for
//! every method, so these wrappers exist to remove a round-trip where the
//! answer is already available (text entities, markdown, MIME types,
//! options, log control) — lib-session-2, S3.
//!
//! Whitelist method: each name below was called through `td_execute` on
//! the **pinned tdjson 1.8.61** DLL and returned a real response (not a
//! null pointer), so the sync property is verified for this pin, not
//! copied from a newer `SynchronousRequests.cpp`. A unit test asserts
//! every name is still a function in `tl/api_1.8.61.tl`.
//!
//! A method outside the whitelist returns a null pointer from
//! `td_execute`; [`call`] maps that to a `TdError` instead of hanging.

use serde_json::{json, Value};

use crate::enums::{JsonValue, LogStream, OptionValue, TextParseMode};
use crate::error::{error_of, TdError};
use crate::types::{
    FormattedText, FoundPositions, LogTags, PushReceiverId, Text, TextEntities,
};

/// Every whitelisted method, as named in the TL schema.
///
/// Public so a client can assert its own coverage; the wrappers below call
/// these exact `@type` values.
pub const SYNC_METHODS: &[&str] = &[
    "getTextEntities",
    "parseTextEntities",
    "parseMarkdown",
    "getMarkdownText",
    "getFileMimeType",
    "getFileExtension",
    "getJsonValue",
    "getJsonString",
    "getOption",
    "setLogVerbosityLevel",
    "getLogStream",
    "setLogStream",
    "searchStringsByPrefix",
    "getCountryFlagEmoji",
    "addLogMessage",
    "getLogTags",
    "cleanFileName",
    "checkQuickReplyShortcutName",
    "getPushReceiverId",
];

/// Reject a null and an error payload before deserializing. Pure, so the
/// classification is covered by unit tests without a loaded DLL.
fn classify(response: Option<Value>) -> Result<Value, TdError> {
    let response = response.ok_or_else(|| TdError {
        code: -1,
        message: "td_execute returned no response; the method is not synchronous".to_owned(),
    })?;
    match error_of(&response) {
        Some(error) => Err(error),
        None => Ok(response),
    }
}

/// Deserialize a synchronous result. A decode failure carries only the
/// position, never the payload.
fn decode<T: serde::de::DeserializeOwned>(response: Value) -> Result<T, TdError> {
    serde_json::from_value(response).map_err(|error| TdError {
        code: -1,
        message: format!(
            "decode failure in a synchronous request at line {} column {}",
            error.line(),
            error.column()
        ),
    })
}

/// Send a synchronous request and deserialize its result.
fn call<T: serde::de::DeserializeOwned>(request: Value) -> Result<T, TdError> {
    decode(classify(crate::execute(request))?)
}

/// Send a synchronous request that answers with `ok`.
fn call_ok(request: Value) -> Result<(), TdError> {
    classify(crate::execute(request)).map(|_| ())
}

/// Extract text entities from a plain text.
pub fn get_text_entities(text: String) -> Result<TextEntities, TdError> {
    call(json!({"@type": "getTextEntities", "text": text}))
}

/// Parse entities out of a plain text with the given parse mode.
pub fn parse_text_entities(
    text: String,
    parse_mode: TextParseMode,
) -> Result<FormattedText, TdError> {
    call(json!({
        "@type": "parseTextEntities",
        "text": text,
        "parse_mode": parse_mode,
    }))
}

/// Parse a Markdown text into a formatted text.
pub fn parse_markdown(text: FormattedText) -> Result<FormattedText, TdError> {
    call(json!({"@type": "parseMarkdown", "text": text}))
}

/// Serialize a formatted text back to Markdown.
pub fn get_markdown_text(text: FormattedText) -> Result<FormattedText, TdError> {
    call(json!({"@type": "getMarkdownText", "text": text}))
}

/// Guessed MIME type of a file name.
pub fn get_file_mime_type(file_name: String) -> Result<Text, TdError> {
    call(json!({"@type": "getFileMimeType", "file_name": file_name}))
}

/// File extension for a MIME type.
pub fn get_file_extension(mime_type: String) -> Result<Text, TdError> {
    call(json!({"@type": "getFileExtension", "mime_type": mime_type}))
}

/// Parse a JSON string into a typed `JsonValue`.
pub fn get_json_value(json_text: String) -> Result<JsonValue, TdError> {
    call(json!({"@type": "getJsonValue", "json": json_text}))
}

/// Serialize a `JsonValue` back into a string.
pub fn get_json_string(json_value: JsonValue) -> Result<Text, TdError> {
    call(json!({"@type": "getJsonString", "json_value": json_value}))
}

/// Read a TDLib option synchronously. Returns `OptionValue`, so the
/// caller decides how to interpret the value type.
pub fn get_option(name: String) -> Result<OptionValue, TdError> {
    call(json!({"@type": "getOption", "name": name}))
}

/// Set the internal log verbosity (`0` fatal … `5` verbose).
pub fn set_log_verbosity_level(new_verbosity_level: i32) -> Result<(), TdError> {
    call_ok(json!({
        "@type": "setLogVerbosityLevel",
        "new_verbosity_level": new_verbosity_level,
    }))
}

/// Current internal log stream.
pub fn get_log_stream() -> Result<LogStream, TdError> {
    call(json!({"@type": "getLogStream"}))
}

/// Redirect the internal log (`logStreamDefault`, `logStreamFile`,
/// `logStreamEmpty`).
pub fn set_log_stream(log_stream: LogStream) -> Result<(), TdError> {
    call_ok(json!({"@type": "setLogStream", "log_stream": log_stream}))
}

/// Positions of `strings` that start with `query`, used for inline
/// mention suggestions.
pub fn search_strings_by_prefix(
    strings: Vec<String>,
    query: String,
    limit: i32,
    return_none_for_empty_query: bool,
) -> Result<FoundPositions, TdError> {
    call(json!({
        "@type": "searchStringsByPrefix",
        "strings": strings,
        "query": query,
        "limit": limit,
        "return_none_for_empty_query": return_none_for_empty_query,
    }))
}

/// Flag emoji for a two-letter country code.
pub fn get_country_flag_emoji(country_code: String) -> Result<Text, TdError> {
    call(json!({"@type": "getCountryFlagEmoji", "country_code": country_code}))
}

/// Add a line to the internal TDLib log (useful for support reports).
pub fn add_log_message(verbosity_level: i32, text: String) -> Result<(), TdError> {
    call_ok(json!({
        "@type": "addLogMessage",
        "verbosity_level": verbosity_level,
        "text": text,
    }))
}

/// All log tags TDLib knows.
pub fn get_log_tags() -> Result<LogTags, TdError> {
    call(json!({"@type": "getLogTags"}))
}

/// Replace characters that are not allowed in a file name.
pub fn clean_file_name(file_name: String) -> Result<Text, TdError> {
    call(json!({"@type": "cleanFileName", "file_name": file_name}))
}

/// Validate a quick-reply shortcut name; answers `ok` or an error.
pub fn check_quick_reply_shortcut_name(name: String) -> Result<(), TdError> {
    call_ok(json!({"@type": "checkQuickReplyShortcutName", "name": name}))
}

/// Extract the push receiver id from a push notification payload.
pub fn get_push_receiver_id(payload: String) -> Result<PushReceiverId, TdError> {
    call(json!({"@type": "getPushReceiverId", "payload": payload}))
}

#[cfg(test)]
mod tests {
    use super::{classify, SYNC_METHODS};
    use crate::error::TdError;
    use serde_json::json;

    const SCHEMA: &str = include_str!("../tl/api_1.8.61.tl");

    fn schema_has_function(name: &str) -> bool {
        SCHEMA
            .lines()
            .any(|line| line.starts_with(&format!("{name} ")) || line.starts_with(&format!("{name}=")))
    }

    #[test]
    fn every_wrapper_is_a_function_in_the_pinned_schema() {
        // A wrapper whose `@type` vanished from the schema is dead code
        // after a schema bump; this test makes that loud.
        assert_eq!(SYNC_METHODS.len(), 19, "update the list with the wrappers");
        for name in SYNC_METHODS {
            assert!(
                schema_has_function(name),
                "{name} is not a function in tl/api_1.8.61.tl"
            );
        }
    }

    #[test]
    fn a_null_response_is_a_local_error() {
        let error = classify(None).expect_err("null must not decode");
        assert_eq!(error.code, -1);
        assert!(error.message.contains("not synchronous"), "{error}");
    }

    #[test]
    fn a_tdlib_error_is_returned_untouched() {
        let error = classify(Some(json!({
            "@type": "error",
            "code": 400,
            "message": "Failed to parse payload as JSON object",
        })))
        .expect_err("error payload must stay an error");
        assert_eq!(
            error,
            TdError {
                code: 400,
                message: "Failed to parse payload as JSON object".to_owned(),
            }
        );
    }

    #[test]
    fn a_result_passes_through() {
        let value = classify(Some(json!({"@type": "text", "text": "x"}))).expect("not an error");
        assert_eq!(value, json!({"@type": "text", "text": "x"}));
    }
}
