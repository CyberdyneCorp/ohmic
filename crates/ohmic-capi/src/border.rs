//! The border to C: every read, write and call through a pointer that the caller gave.
//!
//! Everything that is read is copied at once, so no reference into memory of the caller is left when
//! a function of this module returns.

use std::any::Any;
use std::ffi::{CStr, c_char, c_void};
use std::ptr::NonNull;
use std::sync::Arc;

use crate::failure::{Failure, Outcome};
use crate::handles::OhmicStop;
use crate::texts::Texts;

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

/// `ohmic_rows_fn`: gets rows of a run and the pointer of the caller, and stops the run with any answer
/// but 0.
pub type OhmicRowsFn = unsafe extern "C" fn(*const OhmicRows, *mut c_void) -> i32;

/// `ohmic_rows`: news of a table while it is computed.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicRows {
    /// What this is about: a new table, rows, or the end of a table.
    pub event: i32,
    /// Whether each signal has two numbers in a row.
    pub is_complex: i32,
    /// The number of the table in this run.
    pub table: usize,
    /// What the table holds, such as `tran`.
    pub name: *const c_char,
    /// The names of the signals.
    pub signals: *const *const c_char,
    /// The units of the signals.
    pub units: *const *const c_char,
    /// How many there are.
    pub signal_count: usize,
    /// The number of the first row here. At the end of a table this is how many there were.
    pub first: usize,
    /// How many rows are here.
    pub count: usize,
    /// The numbers, one row after the other.
    pub values: *const f64,
}

/// `ohmic_rows_options`: what to do with rows during a run.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicRowsOptions {
    /// The size of this struct as the caller knows it.
    pub size: usize,
    /// Gets the rows.
    pub function: Option<OhmicRowsFn>,
    /// What `function` gets.
    pub user: *mut c_void,
    /// The most rows of a block. 0 leaves it to Ohmic.
    pub block_rows: usize,
    /// A raw file for the results.
    pub raw_path: *const c_char,
    /// Whether its numbers are text.
    pub raw_ascii: i32,
    /// Whether the results are left without tables.
    pub discard: i32,
}

/// `ohmic_specification_options`: how a specification is read.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicSpecificationOptions {
    /// The size of this struct as the caller knows it.
    pub size: usize,
    /// The name of a text in messages, in whose folder the netlist is looked for.
    pub path: *const c_char,
    /// The program that the netlist was written for.
    pub dialect: *const c_char,
    /// Values for `.param` statements of the netlist.
    pub parameters: *const OhmicValue,
    /// How many there are.
    pub parameter_count: usize,
    /// The seed of the random samples.
    pub seed: u64,
    /// Whether `seed` counts.
    pub has_seed: i32,
    /// Ends the loading.
    pub stop: *const OhmicStop,
}

/// `ohmic_verify_options`: what to verify.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicVerifyOptions {
    /// The size of this struct as the caller knows it.
    pub size: usize,
    /// The only condition to run, from 1, or 0 for all.
    pub condition: usize,
    /// The only random sample to run, from 1, or 0 for all.
    pub sample: u64,
    /// How many threads. 0 means one for each core.
    pub jobs: usize,
    /// Is told the progress.
    pub progress: Option<OhmicProgressFn>,
    /// What `progress` gets.
    pub user: *mut c_void,
    /// Ends the run.
    pub stop: *const OhmicStop,
}

/// `ohmic_optimize_options`: how to look for values.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicOptimizeOptions {
    /// The size of this struct as the caller knows it.
    pub size: usize,
    /// The most simulations, or 0 for the usual number.
    pub simulations: usize,
    /// Chooses the places at which the search looks.
    pub seed: u64,
    /// Whether `seed` counts. Otherwise it is 1.
    pub has_seed: i32,
    /// How many threads. 0 means one for each core.
    pub jobs: usize,
    /// Is told the progress.
    pub progress: Option<OhmicProgressFn>,
    /// What `progress` gets.
    pub user: *mut c_void,
    /// Ends the search.
    pub stop: *const OhmicStop,
}

/// `ohmic_rank_options`: how to rank parts.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicRankOptions {
    /// The size of this struct as the caller knows it.
    pub size: usize,
    /// Whether to rank the parts for every `.meas`, and not only for those with a limit.
    pub all: i32,
    /// How many threads. 0 means one for each core.
    pub jobs: usize,
    /// Is told the progress.
    pub progress: Option<OhmicProgressFn>,
    /// What `progress` gets.
    pub user: *mut c_void,
    /// Ends the run.
    pub stop: *const OhmicStop,
}

/// `ohmic_faults_options`: how to try faults.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicFaultsOptions {
    /// The size of this struct as the caller knows it.
    pub size: usize,
    /// How many threads. 0 means one for each core.
    pub jobs: usize,
    /// Is told the progress.
    pub progress: Option<OhmicProgressFn>,
    /// What `progress` gets.
    pub user: *mut c_void,
    /// Ends the run.
    pub stop: *const OhmicStop,
}

/// `ohmic_input`: a layout or a netlist, as a file or in memory.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicInput {
    /// The size of this struct as the caller knows it.
    pub size: usize,
    /// The file, or the name in messages of what is in memory.
    pub path: *const c_char,
    /// What would be in the file, or null to read it.
    pub data: *const c_void,
    /// How many bytes that are.
    pub data_size: usize,
    /// The cell to look at.
    pub cell: *const c_char,
}

/// `ohmic_layout_options`: how layouts are read and compared.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct OhmicLayoutOptions {
    /// The size of this struct as the caller knows it.
    pub size: usize,
    /// The name of a process, or a file with its layers.
    pub process: *const c_char,
    /// Nets whose pieces are connected outside the cell.
    pub joined: *const *const c_char,
    /// How many there are.
    pub joined_count: usize,
    /// Options of the process, each as `name=value`.
    pub choices: *const *const c_char,
    /// How many there are.
    pub choice_count: usize,
    /// Files with rules for the comparison.
    pub rules: *const *const c_char,
    /// How many there are.
    pub rule_count: usize,
    /// More rules, as a text.
    pub rules_text: *const c_char,
    /// The program that the netlists were written for.
    pub dialect: *const c_char,
    /// Is told the progress.
    pub progress: Option<OhmicProgressFn>,
    /// What `progress` gets.
    pub user: *mut c_void,
    /// Ends the work.
    pub stop: *const OhmicStop,
    /// Whether to compare every device of the whole circuit.
    pub flat: i32,
    /// Files with the cells that the schematic uses.
    pub libraries: *const *const c_char,
    /// How many there are.
    pub library_count: usize,
    /// Names of cells whose inside is not read.
    pub black_boxes: *const *const c_char,
    /// How many there are.
    pub black_box_count: usize,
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

/// Options whose usual values are all 0. `LEAST` is the size in the first version that had the struct:
/// when one grows at its end, write the old size there.
macro_rules! zero_options {
    ($($type:ident, $name:literal, $least:expr;)*) => {$(
        // SAFETY: the struct is `repr(C)`, starts with `size`, and has only numbers, raw pointers and
        // optional pointers to functions, for which null is `None` and all else is a pointer. Whether
        // that can be called is a promise that `Teller::new` and `RowTeller::new` ask for.
        unsafe impl Options for $type {
            const NAME: &'static str = $name;
            const LEAST: usize = $least;
            const USUAL: Self = {
                // SAFETY: as said above, all bits 0 are a valid value of every member.
                let mut usual: Self = unsafe { std::mem::zeroed() };
                usual.size = size_of::<Self>();
                usual
            };
        }
    )*};
}

zero_options! {
    OhmicRowsOptions, "ohmic_rows_options", size_of::<Self>();
    OhmicSpecificationOptions, "ohmic_specification_options", size_of::<Self>();
    OhmicVerifyOptions, "ohmic_verify_options", size_of::<Self>();
    OhmicOptimizeOptions, "ohmic_optimize_options", size_of::<Self>();
    OhmicRankOptions, "ohmic_rank_options", size_of::<Self>();
    OhmicFaultsOptions, "ohmic_faults_options", size_of::<Self>();
    OhmicInput, "ohmic_input", size_of::<Self>();
    OhmicLayoutOptions, "ohmic_layout_options", size_of::<Self>();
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

/// The function for rows of a caller, with its pointer.
#[derive(Clone, Copy)]
pub(crate) struct RowTeller {
    function: OhmicRowsFn,
    user: *mut c_void,
}

impl RowTeller {
    /// # Safety
    ///
    /// As for [`Teller::new`].
    pub(crate) unsafe fn new(function: OhmicRowsFn, user: *mut c_void) -> Self {
        Self { function, user }
    }

    /// Passes rows on. The answer says whether to stop.
    pub(crate) fn tell(self, rows: &OhmicRows) -> bool {
        // SAFETY: `new` was promised that this call is possible. The pointer in here is not `Send`, so
        // this is the thread of the caller. The struct is there until the function returns.
        unsafe { (self.function)(rows, self.user) != 0 }
    }
}

/// A struct for C that only has numbers and pointers.
///
/// # Safety
///
/// Nothing in the type may be bound to a thread: it has numbers, raw pointers to what an [`Arena`]
/// keeps, and arrays of these.
pub(crate) unsafe trait Record: Copy + 'static {}

macro_rules! records {
    ($($type:ident)*) => {$(
        // SAFETY: the struct only has numbers, and pointers that `records` and `trees` take from an arena.
        unsafe impl Record for crate::records::$type {}
    )*};
}

records! {
    OhmicCondition OhmicLimit OhmicVariable OhmicSpecificationData
    OhmicYield OhmicFinding OhmicTally OhmicLimitResult OhmicOptimum OhmicVerificationData
    OhmicPart OhmicEffect OhmicEffects OhmicRanked OhmicRankingData
    OhmicMissedLimit OhmicOverload OhmicFault OhmicFaultReportData
    OhmicExtractedDevice OhmicExtractionData
    OhmicDeviceClass OhmicSizeDifference OhmicPinDifference OhmicWrongNet OhmicWrongPin
    OhmicLonelyDevice OhmicRepeatedCell OhmicComparisonData
}

/// Keeps what records point to. Everything stays at its place, and unchanged, until this is dropped.
#[derive(Default)]
pub(crate) struct Arena {
    texts: Texts,
    // Shared pointers, because moving one does not touch what it points to.
    kept: Vec<Arc<dyn Any>>,
}

/// An array for C: null if it is empty.
pub(crate) type Array<T> = (*const T, usize);

impl Arena {
    pub(crate) fn text(&self, text: &str) -> *const c_char {
        self.texts.give(text)
    }

    /// A text that may be missing.
    pub(crate) fn maybe(&self, text: Option<&str>) -> *const c_char {
        text.map_or(std::ptr::null(), |text| self.text(text))
    }

    pub(crate) fn record<T: Record>(&mut self, record: T) -> *const T {
        let record = Arc::new(record);
        let place = Arc::as_ptr(&record);
        self.kept.push(record);
        place
    }

    pub(crate) fn texts(&mut self, texts: &[impl AsRef<str>]) -> Array<*const c_char> {
        let texts = texts.iter().map(|text| self.text(text.as_ref())).collect();
        self.array(texts)
    }

    pub(crate) fn numbers(&mut self, numbers: Vec<f64>) -> Array<f64> {
        self.array(numbers)
    }

    /// An array of pointers, each to a record.
    pub(crate) fn pointers<T: Record>(&mut self, pointers: Vec<*const T>) -> Array<*const T> {
        self.array(pointers)
    }

    /// The same for records that `make` gives, one for each of `from`.
    pub(crate) fn records<S, T: Record>(
        &mut self,
        from: impl IntoIterator<Item = S>,
        mut make: impl FnMut(&mut Self, S) -> T,
    ) -> Array<*const T> {
        let mut pointers = Vec::new();
        for one in from {
            let record = make(self, one);
            pointers.push(self.record(record));
        }
        self.pointers(pointers)
    }

    fn array<T: 'static>(&mut self, values: Vec<T>) -> Array<T> {
        if values.is_empty() {
            return (std::ptr::null(), 0);
        }
        let values = Arc::new(values);
        let array = (values.as_ptr(), values.len());
        self.kept.push(values);
        array
    }
}

/// A record with all that it points to.
pub(crate) struct Tree<T> {
    root: *const T,
    _arena: Arena,
}

// SAFETY: nothing in here changes after `new`. `T` and what its pointers lead to are texts, numbers and
// further records, which any thread may read, and any thread may free: none of them has a `drop` of its
// own, and the shared pointers of the arena never leave it. Whoever follows a raw pointer is in C, or in an
// `unsafe` block with its own reason.
unsafe impl<T: Record> Send for Tree<T> {}
// SAFETY: as above.
unsafe impl<T: Record> Sync for Tree<T> {}

impl<T: Record> Tree<T> {
    pub(crate) fn new(make: impl FnOnce(&mut Arena) -> T) -> Self {
        let mut arena = Arena::default();
        let root = make(&mut arena);
        Self { root: arena.record(root), _arena: arena }
    }

    /// The place of the first record, which is valid for as long as this lives.
    pub(crate) const fn root(&self) -> *const T {
        self.root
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
    fn a_tree_stays_where_it_is() {
        use crate::records::{OhmicCondition, OhmicWrongNet};
        let tree = Tree::new(|arena| {
            let (parts, part_count) = arena.texts(&["a", "b"]);
            // Enough that the lists of the arena move.
            let many: Vec<_> = (0..100).map(|number| number.to_string()).collect();
            arena.texts(&many);
            OhmicWrongNet { net: arena.text("out"), parts, part_count }
        });
        let tree = std::thread::spawn(|| tree).join().unwrap();
        // SAFETY: the tree is still there.
        let root = unsafe { *tree.root() };
        // SAFETY: as above, and the array has this many elements.
        let parts = unsafe { texts(root.parts, root.part_count, "it") };
        assert_eq!(parts, Ok(vec!["a".to_owned(), "b".to_owned()]));
        let none = Arena::default().records::<(), OhmicCondition>([], |_, ()| unreachable!());
        assert!(none.0.is_null() && none.1 == 0);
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
