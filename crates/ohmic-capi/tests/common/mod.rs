//! Calls the interface as a program in C does.
#![allow(dead_code, reason = "each test uses a part of it")]

use std::ffi::{CStr, CString, c_char};
use std::ptr::{null, null_mut};

use ohmic_capi::*;

/// Calls one function of the interface.
macro_rules! c {
    ($call:expr) => {{
        // SAFETY: the tests pass texts of `CString` or of literals, arrays with their own length, places
        // that are variables, and handles. Where a test passes something wrong, it is something that the
        // interface promises to notice before it reads or writes.
        #[allow(unused_unsafe)]
        unsafe {
            $call
        }
    }};
}
pub(crate) use c;

pub(crate) const OK: i32 = 0;
pub(crate) const ARGUMENT: i32 = 1;
pub(crate) const NETLIST: i32 = 2;
pub(crate) const SIMULATION: i32 = 3;
pub(crate) const NOT_FOUND: i32 = 4;
pub(crate) const FILE: i32 = 5;
pub(crate) const STOPPED: i32 = 6;
pub(crate) const BUSY: i32 = 7;

/// Ten seconds in steps of a nanosecond.
pub(crate) const ENDLESS: &str = "Endless\nV1 a 0 sin(0 1 1meg)\nR1 a 0 1k\n.tran 1n 10\n";

pub(crate) fn c_text(text: &str) -> CString {
    CString::new(text).unwrap()
}

/// Copies a text of the interface, which must be there.
pub(crate) fn text(given: *const c_char) -> String {
    assert!(!given.is_null(), "{}", error());
    // SAFETY: the interface gives texts with an end, and their owner is still there.
    unsafe { CStr::from_ptr(given) }.to_str().unwrap().to_owned()
}

pub(crate) fn error() -> String {
    // SAFETY: this text is always there, and nothing fails before it is copied.
    unsafe { CStr::from_ptr(ohmic_error_text()) }.to_str().unwrap().to_owned()
}

/// Copies numbers of the interface.
pub(crate) fn numbers(first: *const f64, count: usize) -> Vec<f64> {
    if count == 0 {
        assert!(first.is_null());
        return Vec::new();
    }
    // SAFETY: the interface gives as many numbers as it says, and their owner is still there.
    unsafe { std::slice::from_raw_parts(first, count) }.to_vec()
}

pub(crate) fn load(netlist: &str) -> *mut OhmicCircuit {
    let mut circuit = null_mut();
    let netlist = c_text(netlist);
    let status =
        c!(ohmic_circuit_from_text(netlist.as_ptr(), null(), &raw mut circuit, null_mut()));
    assert_eq!(status, OK, "{}", error());
    circuit
}

/// Runs analyses, and returns the status with the results.
pub(crate) fn run_with(
    circuit: *const OhmicCircuit,
    analyses: Option<&str>,
    options: Option<OhmicRunOptions>,
) -> (i32, *mut OhmicResults) {
    let analyses = analyses.map(c_text);
    let analyses = analyses.as_ref().map_or(null(), |text| text.as_ptr());
    let options = options.as_ref().map_or(null(), |options| &raw const *options);
    let mut results = null_mut();
    let status = c!(ohmic_circuit_run(circuit, analyses, options, &raw mut results));
    (status, results)
}

pub(crate) fn run(circuit: *const OhmicCircuit, analyses: Option<&str>) -> *mut OhmicResults {
    let (status, results) = run_with(circuit, analyses, None);
    assert_eq!(status, OK, "{}", error());
    results
}

/// Options that are all 0 but the size, as `{0}` in C gives them.
pub(crate) const fn run_options() -> OhmicRunOptions {
    OhmicRunOptions {
        size: size_of::<OhmicRunOptions>(),
        signals: null(),
        signal_count: 0,
        jobs: 0,
        progress: None,
        user: null_mut(),
        stop: null(),
    }
}

pub(crate) const fn load_options() -> OhmicLoadOptions {
    OhmicLoadOptions {
        size: size_of::<OhmicLoadOptions>(),
        path: null(),
        dialect: null(),
        parameters: null(),
        parameter_count: 0,
        stop: null(),
    }
}

pub(crate) fn analysis(
    results: *const OhmicResults,
    point: usize,
    name: &str,
) -> *const OhmicAnalysis {
    let name = c_text(name);
    let found = c!(ohmic_results_analysis_named(results, point, name.as_ptr()));
    assert!(!found.is_null(), "{}", error());
    found
}

/// The first table of the first analysis at the first point.
pub(crate) fn table(results: *const OhmicResults) -> *const OhmicTable {
    let found = ohmic_analysis_table(ohmic_results_analysis(results, 0, 0), 0);
    assert!(!found.is_null(), "{}", error());
    found
}

pub(crate) fn scale(table: *const OhmicTable) -> Result<Vec<f64>, String> {
    let (mut values, mut rows) = (null(), 7);
    match c!(ohmic_table_scale(table, &raw mut values, &raw mut rows)) {
        OK => Ok(numbers(values, rows)),
        _ => Err(error()),
    }
}

pub(crate) fn real(table: *const OhmicTable, signal: &str) -> Result<Vec<f64>, String> {
    let (mut values, mut rows) = (null(), 7);
    let signal = c_text(signal);
    match c!(ohmic_table_real(table, signal.as_ptr(), &raw mut values, &raw mut rows)) {
        OK => Ok(numbers(values, rows)),
        _ => {
            assert!(values.is_null() && rows == 0);
            Err(error())
        }
    }
}

/// The real and imaginary parts in turn.
pub(crate) fn complex(table: *const OhmicTable, signal: &str) -> Result<Vec<f64>, String> {
    let (mut values, mut rows) = (null(), 7);
    let signal = c_text(signal);
    match c!(ohmic_table_complex(table, signal.as_ptr(), &raw mut values, &raw mut rows)) {
        OK => Ok(numbers(values, 2 * rows)),
        _ => Err(error()),
    }
}

/// All messages of a list, each in one line.
pub(crate) fn messages(list: *const OhmicMessages) -> Vec<String> {
    (0..ohmic_messages_count(list)).map(|index| text(ohmic_messages_full(list, index))).collect()
}

/// So that a comparison shows the difference of single bits.
pub(crate) fn bits(values: &[f64]) -> Vec<u64> {
    values.iter().map(|value| value.to_bits()).collect()
}

/// Options that are all 0 but the size.
#[allow(unused_macros, reason = "each test uses a part of this file")]
macro_rules! zeroed {
    ($type:ty) => {{
        // SAFETY: the structs for options have numbers and pointers, and pointers to functions in an `Option`.
        let mut options: $type = unsafe { std::mem::zeroed() };
        options.size = size_of::<$type>();
        options
    }};
}
#[allow(unused_imports, reason = "as above")]
pub(crate) use zeroed;

/// A record of the interface, which must be there.
pub(crate) fn record<'a, T>(given: *const T) -> &'a T {
    assert!(!given.is_null(), "{}", error());
    // SAFETY: the interface gives records that stay, and the tests free their owner last.
    unsafe { &*given }
}

/// The elements of an array in a record.
pub(crate) fn array<'a, T>(first: *const T, count: usize) -> &'a [T] {
    if count == 0 {
        assert!(first.is_null());
        return &[];
    }
    // SAFETY: as above, and the interface gives as many elements as it says.
    unsafe { std::slice::from_raw_parts(first, count) }
}

/// The records in an array of pointers.
pub(crate) fn records<'a, T>(first: *const *const T, count: usize) -> Vec<&'a T> {
    array(first, count).iter().map(|one| record(*one)).collect()
}

pub(crate) fn texts(first: *const *const c_char, count: usize) -> Vec<String> {
    array(first, count).iter().map(|one| text(*one)).collect()
}

/// A text that may be missing.
pub(crate) fn maybe(given: *const c_char) -> Option<String> {
    (!given.is_null()).then(|| text(given))
}

/// A file of this repository.
pub(crate) fn in_repository(path: &str) -> String {
    format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"))
}

/// A file for one test.
pub(crate) fn written(name: &str, content: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, content).unwrap();
    path.to_str().unwrap().to_owned()
}

pub(crate) fn stop_handle() -> *mut OhmicStop {
    let mut stop = null_mut();
    assert_eq!(c!(ohmic_stop_new(&raw mut stop)), OK);
    stop
}
