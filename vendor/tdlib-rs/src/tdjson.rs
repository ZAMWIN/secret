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

unsafe extern "C" {
    fn td_create_client_id() -> c_int;
    fn td_send(client_id: c_int, request: *const c_char);
    fn td_receive(timeout: c_double) -> *const c_char;
    fn td_execute(client_id: c_int, request: *const c_char) -> *const c_char;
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

/// Run a synchronous local TDLib query via `td_execute` and return
/// its direct JSON response. `None` on an unrepresentable request
/// (interior NUL) or a null response pointer; the caller decides
/// how to classify an `{"@type":"error",...}` payload.
pub(crate) fn execute(client_id: i32, request: &str) -> Option<String> {
    let cstring = CString::new(request).ok()?;
    let response = unsafe { td_execute(client_id, cstring.as_ptr()) };
    if response.is_null() {
        return None;
    }
    Some(
        unsafe { CStr::from_ptr(response) }
            .to_string_lossy()
            .into_owned(),
    )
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
        assert_eq!(super::execute(0, "a\0b"), None);
    }
}
