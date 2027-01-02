//! Versions, errors, numbers and stop handles.

use std::ffi::{CStr, c_char};

use ohmic_base::CancelToken;

use crate::border::{Out, needed_text};
use crate::failure::{Failure, Status, forget, guard, guard_or, last_status, last_text};
use crate::handles::{OhmicStop, find, free, give};
use crate::threads::set_limit;

/// See `OHMIC_ABI_VERSION`.
const ABI_VERSION: u32 = 1;

const VERSION: &CStr =
    match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
        Ok(version) => version,
        Err(_) => c"",
    };

/// The number that changes when programs have to be compiled again.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_abi_version() -> u32 {
    ABI_VERSION
}

/// The version of Ohmic.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_version() -> *const c_char {
    VERSION.as_ptr()
}

/// A sentence about the last error of this thread.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_error_text() -> *const c_char {
    last_text()
}

/// The status of the last error of this thread.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_error_status() -> i32 {
    last_status()
}

/// Forgets the last error of this thread.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_error_clear() {
    forget();
}

/// Sets the most threads that the work of one call may use.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_limit_threads(most: usize) {
    guard_or((), || {
        set_limit(most);
        Ok(())
    });
}

/// A word for a status.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_status_name(status: i32) -> *const c_char {
    let known = Status::ALL.iter().find(|(one, _)| *one as i32 == status);
    known.map_or(c"unknown", |(_, name)| *name).as_ptr()
}

/// Reads a number such as `4.7k`.
///
/// # Safety
///
/// `text` must be null or a text that ends with a zero byte, `value` null or room for a number.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_parse_number(text: *const c_char, value: *mut f64) -> i32 {
    guard(|| {
        // SAFETY: as promised for `text`.
        let text = unsafe { needed_text(text, "the text") }?;
        // SAFETY: as promised for `value`.
        let mut value = unsafe { Out::new(value, "the place for the value") }?;
        let number = ohmic_base::parse_number(text.trim()).filter(|number| number.is_finite());
        value.set(number.ok_or_else(|| Failure::argument(format!("`{text}` is not a number")))?);
        Ok(())
    })
}

/// Makes a stop handle.
///
/// # Safety
///
/// `stop` must be null or room for a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_stop_new(stop: *mut *mut OhmicStop) -> i32 {
    guard(|| {
        // SAFETY: as promised for `stop`.
        let mut stop = unsafe { Out::new(stop, "the place for the stop handle") }?;
        stop.set(std::ptr::null_mut());
        stop.set(give(CancelToken::default())?);
        Ok(())
    })
}

/// Asks everything with this handle to end.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_stop_request(stop: *const OhmicStop) -> i32 {
    guard(|| {
        find(stop)?.cancel();
        Ok(())
    })
}

/// Frees a stop handle.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_stop_free(stop: *mut OhmicStop) {
    guard_or((), || free(stop));
}
