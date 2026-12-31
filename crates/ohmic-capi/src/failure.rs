//! What a function answers, the text of the last error, and panics.

use std::any::Any;
use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};

use ohmic_base::SimError;

/// What `ohmic_status` can be. The numbers are those of `ohmic.h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub(crate) enum Status {
    Ok = 0,
    /// A call makes no sense, as with null or a parameter that does not exist.
    Argument = 1,
    /// The text of the netlist or of an analysis has errors.
    Netlist = 2,
    /// An analysis has no result, or only a part of it.
    Simulation = 3,
    /// There is no such signal, analysis or measurement.
    NotFound = 4,
    /// A file cannot be read.
    File = 5,
    /// The caller asked to stop.
    Stopped = 6,
    /// Another thread uses the live analysis.
    Busy = 7,
    /// A mistake in Ohmic.
    Internal = 8,
}

impl Status {
    pub(crate) const ALL: [(Self, &CStr); 9] = [
        (Self::Ok, c"ok"),
        (Self::Argument, c"argument"),
        (Self::Netlist, c"netlist"),
        (Self::Simulation, c"simulation"),
        (Self::NotFound, c"not found"),
        (Self::File, c"file"),
        (Self::Stopped, c"stopped"),
        (Self::Busy, c"busy"),
        (Self::Internal, c"internal"),
    ];
}

/// Why a function did not do what it was asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    pub(crate) status: Status,
    pub(crate) message: String,
}

pub(crate) type Outcome<T> = Result<T, Failure>;

impl Failure {
    pub(crate) fn new(status: Status, message: impl Into<String>) -> Self {
        Self { status, message: message.into() }
    }

    pub(crate) fn argument(message: impl Into<String>) -> Self {
        Self::new(Status::Argument, message)
    }

    pub(crate) fn not_found(message: impl Into<String>) -> Self {
        Self::new(Status::NotFound, message)
    }

    pub(crate) fn stopped() -> Self {
        Self::new(Status::Stopped, "stopped by the program")
    }

    fn panicked(panic: &(dyn Any + Send)) -> Self {
        Self::new(
            Status::Internal,
            format!(
                "Ohmic failed with an internal error: {}. Please report it with the netlist",
                text_of(panic)
            ),
        )
    }
}

/// For a request that failed before there were results.
impl From<SimError> for Failure {
    fn from(error: SimError) -> Self {
        match error {
            SimError::Request(message) => Self::argument(message),
            SimError::Cancelled => Self::stopped(),
            other => Self::new(Status::Simulation, other.to_string()),
        }
    }
}

/// The text of a panic.
fn text_of(panic: &(dyn Any + Send)) -> &str {
    let text = panic.downcast_ref::<String>().map(String::as_str);
    text.or_else(|| panic.downcast_ref::<&str>().copied()).unwrap_or("unknown reason")
}

/// Makes a panic an error.
pub(crate) fn caught<T>(work: impl FnOnce() -> Outcome<T>) -> Outcome<T> {
    // What a panic leaves half done is only seen by `work` itself: locks here ignore poison because
    // nothing under them can be left in a state that is wrong.
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|panic| Err(Failure::panicked(&*panic)))
}

/// The body of every function that returns a status. Nothing unwinds out of it.
pub(crate) fn guard(work: impl FnOnce() -> Outcome<()>) -> i32 {
    match caught(work) {
        Ok(()) => Status::Ok as i32,
        Err(failure) => {
            let status = failure.status;
            keep(&failure);
            status as i32
        }
    }
}

/// The body of every function that returns a value itself, or `otherwise` after an error.
pub(crate) fn guard_or<T>(otherwise: T, work: impl FnOnce() -> Outcome<T>) -> T {
    caught(work).unwrap_or_else(|failure| {
        keep(&failure);
        otherwise
    })
}

thread_local! {
    static LAST: RefCell<(i32, CString)> = RefCell::default();
}

/// A text for C. No text of C can have a zero byte inside.
pub(crate) fn c_text(text: &str) -> CString {
    CString::new(text.replace('\0', "\u{fffd}")).unwrap_or_default()
}

fn keep(failure: &Failure) {
    let last = (failure.status as i32, c_text(&failure.message));
    // While a thread ends there may be no place left for it.
    let _ = LAST.try_with(|place| place.replace(last));
}

/// Forgets the last error in this thread.
pub(crate) fn forget() {
    let _ = LAST.try_with(RefCell::take);
}

/// The status of the last error in this thread.
pub(crate) fn last_status() -> i32 {
    LAST.try_with(|last| last.borrow().0).unwrap_or_default()
}

/// The text of the last error in this thread. It stays in place until the next one.
pub(crate) fn last_text() -> *const c_char {
    LAST.try_with(|last| last.borrow().1.as_ptr()).unwrap_or(c"".as_ptr())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_becomes_a_status() {
        assert_eq!(guard(|| panic!("a {}", "test")), Status::Internal as i32);
        assert_eq!(guard_or(7, || panic!("a test")), 7);
        let failure = caught::<()>(|| std::panic::panic_any(1)).unwrap_err();
        assert!(failure.message.contains("unknown reason"), "{failure:?}");
    }

    #[test]
    fn names_are_in_the_order_of_the_numbers() {
        for (place, (status, _)) in Status::ALL.iter().enumerate() {
            assert_eq!(*status as usize, place);
        }
    }
}
