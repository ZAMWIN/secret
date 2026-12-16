// Copyright 2020 - developers of the `grammers` project.
// Copyright 2021 - developers of the `tdlib-rs` project.
// Copyright 2024 - developers of the `tgt` project.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_double, c_int};

/// `td_log_message_callback_ptr`: TDLib hands over a borrowed,
/// null-terminated UTF-8 message and its verbosity level.
type LogMessageCallback = unsafe extern "C" fn(c_int, *const c_char);

unsafe extern "C" {
    fn td_create_client_id() -> c_int;
    fn td_send(client_id: c_int, request: *const c_char);
    fn td_receive(timeout: c_double) -> *const c_char;
    // tdjson 1.8.61: `const char *td_execute(const char *request)` — the
    // `client_id` parameter was dropped from the C API. L4 originally
    // bound the two-argument form and passed the id first, which the
    // callee reads as the request pointer; the binding is corrected
    // here (verified against the pinned DLL, lib-session-2).
    fn td_execute(request: *const c_char) -> *const c_char;
    fn td_set_log_message_callback(
        max_verbosity_level: c_int,
        callback: Option<LogMessageCallback>,
    );
}

pub(crate) fn create_client() -> i32 {
    unsafe { td_create_client_id() }
}

pub(crate) fn send(client_id: i32, request: String) {
    let Ok(cstring) = CString::new(request) else {
        // Interior NUL cannot occur for serde_json-built requests
        // (control characters are escaped); never panic regardless.
        log::warn!("dropping tdjson request with an interior NUL byte");
        return;
    };
    unsafe { td_send(client_id, cstring.as_ptr()) }
}

/// Run a synchronous local TDLib query via `td_execute` and return its
/// direct JSON response. `None` on an unrepresentable request (interior
/// NUL) or a null response pointer; the caller decides how to classify
/// an `{"@type":"error",...}` payload.
pub(crate) fn execute(request: &str) -> Option<String> {
    let cstring = CString::new(request).ok()?;
    let response = unsafe { td_execute(cstring.as_ptr()) };
    if response.is_null() {
        return None;
    }
    Some(
        unsafe { CStr::from_ptr(response) }
            .to_string_lossy()
            .into_owned(),
    )
}

/// Install the internal-log callback; `None` removes it. TDLib calls it
/// from its own threads and no TDLib method may be called from inside.
pub(crate) fn set_log_message_callback(
    max_verbosity_level: i32,
    callback: Option<LogMessageCallback>,
) {
    unsafe { td_set_log_message_callback(max_verbosity_level, callback) }
}

pub(crate) fn receive(timeout: f64) -> Option<String> {
    unsafe {
        td_receive(timeout)
            .as_ref()
            .map(|response| CStr::from_ptr(response).to_string_lossy().into_owned())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn execute_rejects_interior_nul_without_calling_tdjson() {
        // No client exists in tests; the NUL check must short-circuit
        // before any FFI call.
        assert_eq!(super::execute("a\0b"), None);
    }
}
