// Copyright 2024 - developers of the `tdlib-rs` project.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

//! Bridge from TDLib's internal log into the `log` crate.
//!
//! `tdjson.h` has one current logging entry point, `td_set_log_message_callback`
//! (the `td_log.h` setters are deprecated since 1.4.0 in favour of the
//! synchronous `setLogStream` / `setLogVerbosityLevel` requests). Before
//! this module the crate bound none of them: a client could raise the
//! verbosity through the API but had nowhere for the lines to go, so
//! TDLib's own network, database and proxy diagnostics never reached
//! `tracing` (lib-session-2, S1).
//!
//! The callback runs on TDLib's threads, must not call back into TDLib
//! and must never unwind: the body is wrapped in `catch_unwind` and only
//! formats borrowed data. Verbosity `0` means a fatal error — TDLib
//! aborts as soon as the callback returns, so it is logged at `error`
//! and the process dies with the message already handed to `log`.

use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

use crate::tdjson;

/// Highest verbosity TDLib documents for the message callback (`5`,
/// verbose debug). Larger values are accepted by TDLib and mapped to
/// `trace`.
pub const MAX_VERBOSITY_LEVEL: i32 = 5;

/// Map a TDLib verbosity level (`0` fatal … `5` verbose, up to `1024`)
/// onto a `log` level.
fn level_for(verbosity: c_int) -> log::Level {
    match verbosity {
        ..=1 => log::Level::Error,
        2 => log::Level::Warn,
        3 => log::Level::Info,
        4 => log::Level::Debug,
        _ => log::Level::Trace,
    }
}

/// Format one borrowed TDLib log line into `log`. Separated from the
/// callback so the mapping stays testable without FFI.
fn forward(level: log::Level, message: *const c_char) {
    if message.is_null() {
        return;
    }
    // TDLib owns the buffer; copy before returning.
    let text = unsafe { CStr::from_ptr(message) }.to_string_lossy();
    log::log!(target: "tdlib", level, "{text}");
}

/// `td_log_message_callback_ptr`. Panics must not cross the FFI
/// boundary, so the whole body is guarded.
unsafe extern "C" fn on_log_message(verbosity: c_int, message: *const c_char) {
    let level = level_for(verbosity);
    let _ = std::panic::catch_unwind(move || forward(level, message));
}

/// Forward TDLib's internal log to `log` (target `tdlib`).
///
/// `max_verbosity_level` is the highest verbosity TDLib should hand
/// over; pass [`MAX_VERBOSITY_LEVEL`] for everything. Calling this again
/// replaces the callback; [`uninstall`] removes it.
///
/// Call it after [`crate::create_client`]: TDLib is initialised lazily on
/// the first request, and the callback only receives lines produced after
/// it is installed.
pub fn install(max_verbosity_level: i32) {
    tdjson::set_log_message_callback(max_verbosity_level, Some(on_log_message));
}

/// Remove the bridge; TDLib falls back to its default sink.
pub fn uninstall() {
    tdjson::set_log_message_callback(0, None);
}

#[cfg(test)]
mod tests {
    use super::{MAX_VERBOSITY_LEVEL, level_for};

    #[test]
    fn verbosity_maps_onto_log_levels() {
        // 0 is a fatal error: TDLib aborts after the callback returns.
        assert_eq!(level_for(0), log::Level::Error);
        assert_eq!(level_for(1), log::Level::Error);
        assert_eq!(level_for(2), log::Level::Warn);
        assert_eq!(level_for(3), log::Level::Info);
        assert_eq!(level_for(4), log::Level::Debug);
        assert_eq!(level_for(5), log::Level::Trace);
        // TDLib accepts levels above 5 up to 1024.
        assert_eq!(level_for(1024), log::Level::Trace);
        assert_eq!(level_for(MAX_VERBOSITY_LEVEL), log::Level::Trace);
    }

    #[test]
    fn negative_verbosity_is_still_an_error() {
        // The header documents "from -1 up to 1024".
        assert_eq!(level_for(-1), log::Level::Error);
    }
}
