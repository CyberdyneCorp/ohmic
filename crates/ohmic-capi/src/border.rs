//! The border to C: every read, write and call through a pointer that the caller gave.
//!
//! Everything that is read is copied at once, so no reference into memory of the caller is left when
//! a function of this module returns.

use std::ffi::{CStr, c_char, c_void};
use std::ptr::NonNull;

use crate::failure::{Failure, Outcome};
use crate::handles::OhmicStop;

/// `ohmic_value`: a name with a number.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicValue {
    /// Such as `r`, `r2[r]` or `x1.m1[w]`.
    pub name: *const c_char,
    /// The number.
    pub value: f64,
}

/// `ohmic_axis`: a name with all values that it takes in a sweep.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicAxis {
    /// As in [`OhmicValue`].
    pub name: *const c_char,
    /// The first of the values.
    pub values: *const f64,
    /// How many there are.
    pub count: usize,
}

/// `ohmic_point`: what a source does at a time.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicPoint {
    /// In seconds.
    pub time: f64,
    /// In volts or amperes.
    pub value: f64,
}

/// `ohmic_progress_fn`: gets the part that is done and the pointer of the caller, and stops the run
/// with any answer but 0.
pub type OhmicProgressFn = unsafe extern "C" fn(f64, *mut c_void) -> i32;

/// `ohmic_load_options`: how a netlist is read.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicLoadOptions {
    /// The size of this struct as the caller knows it.
    pub size: usize,
    /// The name of a text in messages, in whose folder included files are looked for.
    pub path: *const c_char,
    /// `ngspice`, `hspice`, `pspice` or `ltspice`.
    pub dialect: *const c_char,
    /// Values for `.param` statements.
    pub parameters: *const OhmicValue,
    /// How many there are.
    pub parameter_count: usize,
    /// Ends the loading.
    pub stop: *const OhmicStop,
}

/// `ohmic_run_options`: how analyses run.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicRunOptions {
    /// The size of this struct as the caller knows it.
    pub size: usize,
    /// The names of the signals to keep.
    pub signals: *const *const c_char,
    /// How many there are. None means all signals.
    pub signal_count: usize,
    /// How many threads a sweep uses. 0 means one for each core.
    pub jobs: usize,
    /// Is told the progress.
    pub progress: Option<OhmicProgressFn>,
    /// What `progress` gets.
    pub user: *mut c_void,
    /// Ends the run.
    pub stop: *const OhmicStop,
}

/// A struct of the caller that begins with its size, and may get more members at its end.
///
/// # Safety
///
/// The type must be `repr(C)` with the size as its first member, a `usize`, and every pattern of bits
/// must be a valid value of it.
pub(crate) unsafe trait Options: Copy {
    const NAME: &'static str;
    /// The size in the first version that had it.
    const LEAST: usize;
    /// What a caller gets who gives none.
    const USUAL: Self;
}

// SAFETY: the struct is `repr(C)`, starts with `size`, and has only numbers and raw pointers.
unsafe impl Options for OhmicLoadOptions {
    const NAME: &'static str = "ohmic_load_options";
    const LEAST: usize = size_of::<Self>();
    const USUAL: Self = Self {
        size: size_of::<Self>(),
        path: std::ptr::null(),
        dialect: std::ptr::null(),
        parameters: std::ptr::null(),
        parameter_count: 0,
        stop: std::ptr::null(),
    };
}

// SAFETY: the struct is `repr(C)`, starts with `size`, and has only numbers, raw pointers and an
// optional pointer to a function, for which null is `None` and all else is a pointer. Whether that can
// be called is a promise that `Teller::new` asks for.
unsafe impl Options for OhmicRunOptions {
    const NAME: &'static str = "ohmic_run_options";
    const LEAST: usize = size_of::<Self>();
    const USUAL: Self = Self {
        size: size_of::<Self>(),
        signals: std::ptr::null(),
        signal_count: 0,
        jobs: 0,
        progress: None,
        user: std::ptr::null_mut(),
        stop: std::ptr::null(),
    };
}

/// Copies the options of the caller. Null stands for the usual ones.
///
/// # Safety
///
/// `given` must be null, or point to a `size` and as many bytes as that says, all of them set. No other
/// thread may change them during the call.
pub(crate) unsafe fn options<T: Options>(given: *const T) -> Outcome<T> {
    if given.is_null() {
        return Ok(T::USUAL);
    }
    check_place(given, T::NAME)?;
    // SAFETY: the pointer is aligned for the struct, whose first member is the size, and the caller
    // promises that this is there.
    let size = unsafe { given.cast::<usize>().read() };
    if size < T::LEAST {
        let (name, least) = (T::NAME, T::LEAST);
        let message = format!("`size` in {name} is {size}; set it to sizeof({name}), here {least}");
        return Err(Failure::argument(message));
    }
    if size > size_of::<T>() {
        let message = format!(
            "{} has {size} bytes, but this library knows only {}; the header is newer than the library",
            T::NAME,
            size_of::<T>()
        );
        return Err(Failure::argument(message));
    }
    let mut options = T::USUAL;
    let to = (&raw mut options).cast::<u8>();
    // SAFETY: the caller promises `size` bytes, which is not more than `options` has. That is a new
    // variable, so the two do not overlap, and `Options` promises that all bits are valid.
    unsafe { given.cast::<u8>().copy_to_nonoverlapping(to, size) };
    Ok(options)
}

/// Copies a text. Null gives `None`.
///
/// # Safety
///
/// `text` must be null or point to a text with a zero byte at its end, which no other thread changes
/// during the call.
pub(crate) unsafe fn text(text: *const c_char, what: &str) -> Outcome<Option<String>> {
    if text.is_null() {
        return Ok(None);
    }
    // SAFETY: the caller promises a text with an end that nobody changes. The reference ends below.
    let bytes = unsafe { CStr::from_ptr(text) };
    match bytes.to_str() {
        Ok(text) => Ok(Some(text.to_owned())),
        Err(error) => {
            let place = error.valid_up_to();
            Err(Failure::argument(format!("{what} is not UTF-8 from byte {place} on")))
        }
    }
}

/// Copies a text that must be there.
///
/// # Safety
///
/// As for [`text`].
pub(crate) unsafe fn needed_text(given: *const c_char, what: &str) -> Outcome<String> {
    // SAFETY: the caller makes the same promise.
    unsafe { text(given, what) }?.ok_or_else(|| is_null(what))
}

/// Copies an array. Null is an empty one if `count` is 0.
///
/// # Safety
///
/// `first` must be null or point to `count` elements that are set, and that no other thread changes
/// during the call.
pub(crate) unsafe fn list<T: Copy>(first: *const T, count: usize, what: &str) -> Outcome<Vec<T>> {
    if count == 0 {
        return Ok(Vec::new());
    }
    check_place(first, what)?;
    let largest = isize::MAX.unsigned_abs() / size_of::<T>().max(1);
    if count > largest {
        return Err(Failure::argument(format!("{what} cannot have {count} elements")));
    }
    // SAFETY: the pointer is aligned and not null, the size fits into the address space, and the caller
    // promises that the elements are there. The slice ends with this statement.
    Ok(unsafe { std::slice::from_raw_parts(first, count) }.to_vec())
}

/// Copies an array of texts, none of which may be null.
///
/// # Safety
///
/// As for [`list`], and each element must be as for [`text`].
pub(crate) unsafe fn texts(
    first: *const *const c_char,
    count: usize,
    what: &str,
) -> Outcome<Vec<String>> {
    // SAFETY: the caller makes the same promise.
    let given = unsafe { list(first, count, what) }?;
    // SAFETY: the caller promises that each element is null or a text.
    given.into_iter().map(|one| unsafe { needed_text(one, what) }).collect()
}

/// Copies names with their numbers.
///
/// # Safety
///
/// As for [`list`], and each name must be as for [`text`].
pub(crate) unsafe fn values(
    first: *const OhmicValue,
    count: usize,
    what: &str,
) -> Outcome<Vec<(String, f64)>> {
    // SAFETY: the caller makes the same promise.
    let given = unsafe { list(first, count, what) }?;
    // SAFETY: the caller promises that each name is null or a text.
    let name = |name| unsafe { needed_text(name, "a name") };
    given.into_iter().map(|one| Ok((name(one.name)?, one.value))).collect()
}

/// Copies names with all their numbers.
///
/// # Safety
///
/// As for [`list`], also for the values of each element, whose name must be as for [`text`].
pub(crate) unsafe fn axes(
    first: *const OhmicAxis,
    count: usize,
) -> Outcome<Vec<(String, Vec<f64>)>> {
    // SAFETY: the caller makes the same promise.
    let given = unsafe { list(first, count, "the list of axes") }?;
    let axis = |one: OhmicAxis| {
        // SAFETY: the caller promises that the name is null or a text.
        let name = unsafe { needed_text(one.name, "the name of an axis") }?;
        // SAFETY: the caller promises that there are `count` values.
        let values = unsafe { list(one.values, one.count, "the list of values of an axis") }?;
        Ok((name, values))
    };
    given.into_iter().map(axis).collect()
}

/// A place of the caller for one result.
pub(crate) struct Out<T>(NonNull<T>);

impl<T> Out<T> {
    /// Takes a place that must be there.
    ///
    /// # Safety
    ///
    /// `place` must be null or point to room for a `T`, which nobody else uses until the value that this
    /// returns is gone.
    pub(crate) unsafe fn new(place: *mut T, what: &str) -> Outcome<Self> {
        check_place(place, what)?;
        NonNull::new(place).map(Self).ok_or_else(|| is_null(what))
    }

    /// Takes a place that a caller without interest in this result leaves null.
    ///
    /// # Safety
    ///
    /// As for [`new`](Self::new).
    pub(crate) unsafe fn maybe(place: *mut T, what: &str) -> Outcome<Option<Self>> {
        if place.is_null() {
            return Ok(None);
        }
        // SAFETY: the caller makes the same promise.
        unsafe { Self::new(place, what) }.map(Some)
    }

    pub(crate) fn set(&mut self, value: T) {
        // SAFETY: `new` was promised room that nobody else uses, and has checked that it is aligned.
        // What was there before is memory of C, which needs no `drop`.
        unsafe { self.0.write(value) };
    }
}

/// The function for progress of a caller, with its pointer.
#[derive(Clone, Copy)]
pub(crate) struct Teller {
    function: OhmicProgressFn,
    user: *mut c_void,
}

impl Teller {
    /// # Safety
    ///
    /// `function` must be a function of this type that can be called with `user` on this thread for as
    /// long as the value lives, and that returns in the ordinary way.
    pub(crate) unsafe fn new(function: OhmicProgressFn, user: *mut c_void) -> Self {
        Self { function, user }
    }

    /// Tells the part that is done. The answer says whether to stop.
    pub(crate) fn tell(self, done: f64) -> bool {
        // SAFETY: `new` was promised that this call is possible. The pointer in here is not `Send`, so
        // this is the thread of the caller.
        unsafe { (self.function)(done, self.user) != 0 }
    }
}

fn is_null(what: &str) -> Failure {
    Failure::argument(format!("{what} is null"))
}

fn check_place<T>(place: *const T, what: &str) -> Outcome<()> {
    if place.is_null() {
        return Err(is_null(what));
    }
    if !place.is_aligned() {
        return Err(Failure::argument(format!(
            "{what} is not aligned to {} bytes",
            align_of::<T>()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message<T>(outcome: Outcome<T>) -> String {
        outcome.err().map(|failure| failure.message).unwrap_or_default()
    }

    #[test]
    fn texts_are_checked() {
        // SAFETY: these are null, or texts with an end.
        let read = |given: *const c_char| unsafe { text(given, "it") };
        assert_eq!(read(std::ptr::null()), Ok(None));
        assert_eq!(read(c"5 \u{3a9}".as_ptr()), Ok(Some("5 \u{3a9}".to_owned())));
        assert_eq!(message(read(c"ab\xff".as_ptr())), "it is not UTF-8 from byte 2 on");
        // SAFETY: null is allowed.
        assert_eq!(message(unsafe { needed_text(std::ptr::null(), "it") }), "it is null");
    }

    #[test]
    fn arrays_are_checked() {
        let numbers = [1.0, 2.0, 3.0];
        // SAFETY: the array has three elements, and the other pointers are refused before they are read.
        let read = |first, count| unsafe { list::<f64>(first, count, "it") };
        assert_eq!(read(numbers.as_ptr(), 3), Ok(numbers.to_vec()));
        assert_eq!(read(std::ptr::null(), 0), Ok(Vec::new()));
        assert_eq!(message(read(std::ptr::null(), 1)), "it is null");
        let crooked = numbers.as_ptr().wrapping_byte_add(1);
        assert_eq!(message(read(crooked, 1)), "it is not aligned to 8 bytes");
        assert!(message(read(numbers.as_ptr(), usize::MAX)).starts_with("it cannot have"));
        assert!(message(read(numbers.as_ptr(), usize::MAX / 8)).starts_with("it cannot have"));
    }

    #[test]
    fn options_of_another_size_are_refused() {
        // SAFETY: the pointers are null or to a whole struct, and wrong sizes are refused before more
        // than the size is read.
        let read = |given: *const OhmicRunOptions| unsafe { options(given) };
        assert_eq!(read(std::ptr::null()).unwrap().jobs, 0);
        let given = OhmicRunOptions { jobs: 3, ..OhmicRunOptions::USUAL };
        assert_eq!(read(&raw const given).unwrap().jobs, 3);
        let given = OhmicRunOptions { size: 0, ..given };
        assert!(message(read(&raw const given)).contains("set it to sizeof(ohmic_run_options)"));
        let given = OhmicRunOptions { size: 1000, ..given };
        assert!(message(read(&raw const given)).contains("newer than the library"));
    }

    #[test]
    fn results_need_a_place() {
        let mut number = 1.0;
        // SAFETY: this is room for a number that nothing else uses.
        unsafe { Out::new(&raw mut number, "it") }.unwrap().set(2.0);
        assert_eq!(number, 2.0);
        // SAFETY: null is allowed.
        assert_eq!(message(unsafe { Out::<f64>::new(std::ptr::null_mut(), "it") }), "it is null");
        // SAFETY: null is allowed.
        assert!(unsafe { Out::<f64>::maybe(std::ptr::null_mut(), "it") }.unwrap().is_none());
    }
}
