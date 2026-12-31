//! Tables and their signals.

use std::ffi::c_char;
use std::ptr::null;

use crate::border::{Out, needed_text};
use crate::failure::{Outcome, guard, guard_or};
use crate::handles::{OhmicTable, find};
use crate::messages::at;
use crate::results::TablePart;
use crate::signals::Numbers;

/// Writes where numbers are.
///
/// # Safety
///
/// `values` and `rows` must be null or room for a pointer and a number.
unsafe fn hand_out(
    values: *mut *const f64,
    rows: *mut usize,
    find: impl FnOnce() -> Outcome<Numbers>,
) -> Outcome<()> {
    // SAFETY: as promised for `values`.
    let mut values = unsafe { Out::new(values, "the place for the values") }?;
    // SAFETY: as promised for `rows`.
    let mut rows = unsafe { Out::new(rows, "the place for the number of rows") }?;
    values.set(null());
    rows.set(0);
    let numbers = find()?;
    values.set(numbers.first);
    rows.set(numbers.rows);
    Ok(())
}

/// Tells something about a table, or 0 if it is none.
fn tell<T: Default>(table: *const OhmicTable, part: impl FnOnce(&ohmic_results::Table) -> T) -> T {
    guard_or(T::default(), || Ok(part(find(table)?.get())))
}

/// A text of a table, which the results keep.
fn text(table: *const OhmicTable, part: impl FnOnce(&TablePart) -> Outcome<&str>) -> *const c_char {
    guard_or(null(), || {
        let table = find(table)?;
        Ok(table.owner.results.texts.give(part(&table)?))
    })
}

/// What the table holds.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_table_name(table: *const OhmicTable) -> *const c_char {
    text(table, |table| Ok(table.get().info.analysis))
}

/// How many values each signal has.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_table_row_count(table: *const OhmicTable) -> usize {
    tell(table, ohmic_results::Table::rows)
}

/// Whether the analysis reached its end.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_table_is_complete(table: *const OhmicTable) -> i32 {
    tell(table, |table| i32::from(table.complete))
}

/// Whether the signals are complex.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_table_is_complex(table: *const OhmicTable) -> i32 {
    tell(table, |table| i32::from(table.info.complex))
}

/// Whether the signals depend on a scale.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_table_has_scale(table: *const OhmicTable) -> i32 {
    tell(table, |table| i32::from(table.info.has_scale()))
}

/// How many signals the table has.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_table_signal_count(table: *const OhmicTable) -> usize {
    tell(table, |table| table.info.variables.len())
}

/// The name of a signal.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_table_signal_name(table: *const OhmicTable, index: usize) -> *const c_char {
    text(table, |table| Ok(&*at(&table.get().info.variables, index, "signal")?.name))
}

/// The unit of a signal.
///
/// # Safety
///
/// `signal` must be null or a text that ends with a zero byte.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_table_unit(
    table: *const OhmicTable,
    signal: *const c_char,
) -> *const c_char {
    guard_or(null(), || {
        // SAFETY: as promised for `signal`.
        let signal = unsafe { needed_text(signal, "the name of the signal") }?;
        let table = find(table)?;
        Ok(table.owner.results.texts.give(table.unit(&signal)?))
    })
}

/// The time, frequency or swept value of each row.
///
/// # Safety
///
/// `values` and `rows` must be null or room for a pointer and a number.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_table_scale(
    table: *const OhmicTable,
    values: *mut *const f64,
    rows: *mut usize,
) -> i32 {
    // SAFETY: as promised for the places.
    guard(|| unsafe { hand_out(values, rows, || find(table)?.scale()) })
}

/// The values of a real signal.
///
/// # Safety
///
/// `signal` must be null or a text that ends with a zero byte, and the last two null or room for a
/// pointer and a number.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_table_real(
    table: *const OhmicTable,
    signal: *const c_char,
    values: *mut *const f64,
    rows: *mut usize,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `signal`.
        let signal = unsafe { needed_text(signal, "the name of the signal") }?;
        // SAFETY: as promised for the places.
        unsafe { hand_out(values, rows, || find(table)?.real(&signal)) }
    })
}

/// The values of a complex signal, the real and the imaginary part in turn.
///
/// # Safety
///
/// As for [`ohmic_table_real`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_table_complex(
    table: *const OhmicTable,
    signal: *const c_char,
    values: *mut *const f64,
    rows: *mut usize,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `signal`.
        let signal = unsafe { needed_text(signal, "the name of the signal") }?;
        // SAFETY: as promised for the places.
        unsafe { hand_out(values, rows, || find(table)?.complex(&signal)) }
    })
}
