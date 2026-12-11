// Copyright 2020 - developers of the `grammers` project.
// Copyright 2021 - developers of the `tdlib-rs` project.
// Copyright 2024 - developers of the `tgt` and `tdlib-rs` projects.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.
pub mod build;
mod generated;
mod observer;
mod tdjson;

pub use generated::{enums, functions, types};

use enums::Update;
use once_cell::sync::Lazy;
use serde_json::Value;
use std::sync::atomic::{AtomicU32, Ordering};

static EXTRA_COUNTER: AtomicU32 = AtomicU32::new(0);
static OBSERVER: Lazy<observer::Observer> = Lazy::new(observer::Observer::new);

/// Create a TdLib client returning its id. Note that to start receiving
/// updates for a client you need to send at least a request with it first.
pub fn create_client() -> i32 {
    tdjson::create_client()
}

/// Receive a single update or response from TdLib. If it's an update, it
/// returns a tuple with the `Update` and the associated `client_id`.
/// Note that to start receiving updates for a client you need to send
/// at least a request with it first.
/// Parse one tdjson line. Errors carry only a static class, never the
/// payload (which can be large or sensitive).
fn parse_response_json(text: &str) -> Result<Value, &'static str> {
    serde_json::from_str(text).map_err(|_| "malformed_json")
}

fn client_id_of(response: &Value) -> Option<i32> {
    let raw = response.get("@client_id")?.as_i64()?;
    i32::try_from(raw).ok()
}

pub fn receive() -> Option<(Update, i32)> {
    let response_str = tdjson::receive(2.0)?;
    let response = match parse_response_json(&response_str) {
        Ok(response) => response,
        Err(class) => {
            log::warn!("dropping tdjson response: {class}");
            return None;
        }
    };

    match response.get("@extra") {
        Some(_) => {
            OBSERVER.notify(response);
            None
        }
        None => {
            let Some(client_id) = client_id_of(&response) else {
                log::warn!("dropping tdjson response without a numeric @client_id");
                return None;
            };
            match serde_json::from_value(response) {
                Ok(update) => Some((update, client_id)),
                Err(e) => {
                    log::warn!("dropping unparseable tdjson update: {e}");
                    None
                }
            }
        }
    }
}

pub(crate) async fn send_request(client_id: i32, mut request: Value) -> Value {
    let extra = EXTRA_COUNTER.fetch_add(1, Ordering::Relaxed);
    request["@extra"] = Value::Number(extra.into());

    let receiver = OBSERVER.subscribe(extra);
    tdjson::send(client_id, request.to_string());

    match receiver.await {
        Ok(response) => response,
        Err(_) => {
            log::warn!("tdjson request sender dropped");
            Value::Null
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{client_id_of, parse_response_json};
    use serde_json::json;

    #[test]
    fn malformed_lines_are_classified_without_panicking() {
        assert_eq!(parse_response_json("not json"), Err("malformed_json"));
        assert_eq!(parse_response_json(""), Err("malformed_json"));
        assert!(parse_response_json(r#"{"@type":"ok"}"#).is_ok());
    }

    #[test]
    fn client_ids_must_be_present_numbers() {
        assert_eq!(client_id_of(&json!({"@client_id": 7})), Some(7));
        assert_eq!(client_id_of(&json!({})), None);
        assert_eq!(client_id_of(&json!({"@client_id": "7"})), None);
    }
}
