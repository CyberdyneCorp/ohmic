//! Functions that a library calls.

use std::ffi::{CStr, c_char, c_void};

use ohmic_models::limit;

use crate::abi::{
    Data, LOG_ERROR, LOG_FATAL, LOG_FORMAT_FAILED, LOG_LEVEL_MASK, LOG_WARNING, LogFn,
};
use crate::messages;

/// Drain-source voltage at the first iteration.
const FIRST_DRAIN: f64 = 0.1;
/// Gate voltage above the threshold at the first iteration.
const FIRST_DRIVE: f64 = 0.1;

/// Receives the text of `$display`, `$warning` and the like. The handle is a
/// pointer to a `String` with the name of the element or model.
pub(super) extern "C" fn log(handle: Data, text: *const c_char, level: u32) {
    if handle.is_null() || text.is_null() {
        return;
    }
    // SAFETY: the library passes back the handle that `Module` gave to the
    // call now running, which points to a `String` that outlives the call.
    let caller = unsafe { &*handle.cast::<String>() };
    // SAFETY: the text is a C string that stays valid during this call.
    let text = unsafe { CStr::from_ptr(text) }.to_string_lossy();
    let broken = if level & LOG_FORMAT_FAILED != 0 { "cannot format " } else { "" };
    let line = |kind| format!("{caller}: {kind}{broken}{}", text.trim_end());
    match level & LOG_LEVEL_MASK {
        LOG_WARNING => messages::warn(line("")),
        LOG_ERROR => messages::warn(line("error: ")),
        LOG_FATAL => messages::warn(line("fatal: ")),
        _ => messages::note(line("")),
    }
}

/// The type is checked here because the library holds only a plain pointer.
pub(super) const LOG: LogFn = log;

/// The functions that `$limit` can name: the name, how many arguments it has
/// after the new and old voltage, and its address.
pub(super) fn limit_functions() -> [(&'static str, u32, *mut c_void); 4] {
    [
        ("pnjlim", 2, pnjlim as *mut c_void),
        ("limvds", 0, limvds as *mut c_void),
        ("fetlim", 1, fetlim as *mut c_void),
        ("limitlog", 1, limitlog as *mut c_void),
    ]
}

/// Reports the result of limiting. `check` tells the library that it did not
/// evaluate at `new`; it then asks for another iteration.
fn finish(check: *mut bool, start: Option<f64>, new: f64, limited: impl FnOnce() -> f64) -> f64 {
    let value = start.unwrap_or_else(limited);
    if !check.is_null() {
        // SAFETY: `check` points to a variable of the calling library.
        unsafe { check.write(start.is_some() || value != new) };
    }
    value
}

extern "C" fn pnjlim(
    first: u8,
    check: *mut bool,
    new: f64,
    old: f64,
    scale: f64,
    critical: f64,
) -> f64 {
    let start = (first != 0).then_some(critical);
    finish(check, start, new, || limit::junction(new, old, scale, critical))
}

extern "C" fn limvds(first: u8, check: *mut bool, new: f64, old: f64) -> f64 {
    let start = (first != 0).then_some(FIRST_DRAIN);
    finish(check, start, new, || limit::drain(new, old))
}

extern "C" fn fetlim(first: u8, check: *mut bool, new: f64, old: f64, threshold: f64) -> f64 {
    let start = (first != 0).then_some(threshold + FIRST_DRIVE);
    finish(check, start, new, || limit::gate(new, old, threshold))
}

extern "C" fn limitlog(first: u8, check: *mut bool, new: f64, old: f64, tolerance: f64) -> f64 {
    let start = (first != 0).then_some(0.0);
    finish(check, start, new, || logarithmic(new, old, tolerance))
}

/// Lets a value move freely by `tolerance`, and beyond that only by the
/// logarithm of the excess.
fn logarithmic(new: f64, old: f64, tolerance: f64) -> f64 {
    let step = new - old;
    if step.abs() > tolerance {
        old + (tolerance + (step.abs() / tolerance).log10()).copysign(step)
    } else {
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flag_tells_whether_the_value_was_changed() {
        let mut check = false;
        assert_eq!(pnjlim(1, &raw mut check, 0.3, 0.0, 0.025, 0.7), 0.7);
        assert!(check);
        assert_eq!(pnjlim(0, &raw mut check, 0.71, 0.7, 0.025, 0.7), 0.71);
        assert!(!check);
        assert!(pnjlim(0, &raw mut check, 5.0, 0.7, 0.025, 0.7) < 1.0);
        assert!(check);
        assert_eq!(limvds(0, &raw mut check, 9.0, 1.0), 4.0);
        assert!(check);
        assert_eq!(fetlim(1, &raw mut check, 9.0, 1.0, 0.5), 0.6);
    }

    #[test]
    fn logarithmic_steps() {
        assert_eq!(logarithmic(1.5, 1.0, 1.0), 1.5);
        assert_eq!(logarithmic(101.0, 1.0, 1.0), 4.0);
        assert_eq!(logarithmic(-99.0, 1.0, 1.0), -2.0);
    }
}
