//! Results: their points and analyses.

use std::ffi::c_char;
use std::ptr::null;
use std::sync::Arc;

use crate::border::{Out, needed_text};
use crate::failure::{Outcome, guard, guard_or};
use crate::handles::{OhmicAnalysis, OhmicMessages, OhmicResults, OhmicTable, Part, find, free};
use crate::messages::at;
use crate::results::{Analysis, AnalysisPart, Harmonics, Point, TablePart};

/// The handle of an analysis.
fn give_analysis(part: AnalysisPart) -> Outcome<*const OhmicAnalysis> {
    let results = Arc::clone(&part.results);
    results.parts.give(Part::Analysis(part.point, part.analysis), part)
}

/// The handle of a table.
fn give_table(part: TablePart) -> Outcome<*const OhmicTable> {
    let AnalysisPart { results, point, analysis } = part.owner.clone();
    results.parts.give(Part::Table(point, analysis, part.table), part)
}

/// A text of a point, which the results keep.
fn point_text(
    results: *const OhmicResults,
    point: usize,
    part: impl FnOnce(&Point) -> &Option<String>,
) -> *const c_char {
    guard_or(null(), || {
        let results = find(results)?;
        let text = part(results.point(point)?).as_deref().unwrap_or_default();
        Ok(results.texts.give(text))
    })
}

/// A text of an analysis, which the results keep.
fn analysis_text(
    analysis: *const OhmicAnalysis,
    part: impl FnOnce(&Analysis) -> Outcome<&str>,
) -> *const c_char {
    guard_or(null(), || {
        let analysis = find(analysis)?;
        Ok(analysis.results.texts.give(part(analysis.get())?))
    })
}

fn harmonics(analysis: &Analysis, index: usize) -> Outcome<&Harmonics> {
    at(&analysis.fourier, index, "result of .four")
}

/// Frees results and all their parts.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_results_free(results: *mut OhmicResults) {
    guard_or((), || free(results));
}

/// The warnings about the results.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_results_messages(results: *const OhmicResults) -> *const OhmicMessages {
    guard_or(null(), || {
        let results = find(results)?;
        results.parts.give(Part::Messages, Arc::clone(&results.messages))
    })
}

/// How many points there are.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_results_point_count(results: *const OhmicResults) -> usize {
    guard_or(0, || Ok(find(results)?.points.len()))
}

/// How many values of a point differ from the circuit.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_results_value_count(results: *const OhmicResults, point: usize) -> usize {
    guard_or(0, || Ok(find(results)?.point(point)?.values.len()))
}

/// One of these values with its name.
///
/// # Safety
///
/// `name` and `value` must be null or room for a pointer and a number.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_results_value(
    results: *const OhmicResults,
    point: usize,
    index: usize,
    name: *mut *const c_char,
    value: *mut f64,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `name`.
        let mut name = unsafe { Out::new(name, "the place for the name") }?;
        // SAFETY: as promised for `value`.
        let mut value = unsafe { Out::new(value, "the place for the value") }?;
        let results = find(results)?;
        let (known, number) = at(&results.point(point)?.values, index, "value")?;
        name.set(results.texts.give(known));
        value.set(*number);
        Ok(())
    })
}

/// The title of the `.alter` block of a point.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_results_point_name(
    results: *const OhmicResults,
    point: usize,
) -> *const c_char {
    point_text(results, point, |point| &point.name)
}

/// Why a point has no analyses.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_results_point_error(
    results: *const OhmicResults,
    point: usize,
) -> *const c_char {
    point_text(results, point, |point| &point.error)
}

/// How many analyses a point has.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_results_analysis_count(
    results: *const OhmicResults,
    point: usize,
) -> usize {
    guard_or(0, || Ok(find(results)?.point(point)?.analyses.len()))
}

/// An analysis by its number.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_results_analysis(
    results: *const OhmicResults,
    point: usize,
    index: usize,
) -> *const OhmicAnalysis {
    guard_or(null(), || give_analysis(AnalysisPart::new(find(results)?, point, index)?))
}

/// An analysis by its name.
///
/// # Safety
///
/// `name` must be null or a text that ends with a zero byte.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_results_analysis_named(
    results: *const OhmicResults,
    point: usize,
    name: *const c_char,
) -> *const OhmicAnalysis {
    guard_or(null(), || {
        // SAFETY: as promised for `name`.
        let name = unsafe { needed_text(name, "the name of the analysis") }?;
        give_analysis(AnalysisPart::named(find(results)?, point, &name)?)
    })
}

/// The name of the statement.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_analysis_name(analysis: *const OhmicAnalysis) -> *const c_char {
    analysis_text(analysis, |analysis| Ok(analysis.name))
}

/// Why an analysis stopped early.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_analysis_error(analysis: *const OhmicAnalysis) -> *const c_char {
    analysis_text(analysis, |analysis| Ok(analysis.error.as_deref().unwrap_or_default()))
}

/// How many tables an analysis has.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_analysis_table_count(analysis: *const OhmicAnalysis) -> usize {
    guard_or(0, || Ok(find(analysis)?.get().tables.len()))
}

/// A table by its number.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_analysis_table(
    analysis: *const OhmicAnalysis,
    index: usize,
) -> *const OhmicTable {
    guard_or(null(), || give_table(find(analysis)?.table(index)?))
}

/// A table by its name.
///
/// # Safety
///
/// `name` must be null or a text that ends with a zero byte.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_analysis_table_named(
    analysis: *const OhmicAnalysis,
    name: *const c_char,
) -> *const OhmicTable {
    guard_or(null(), || {
        // SAFETY: as promised for `name`.
        let name = unsafe { needed_text(name, "the name of the table") }?;
        give_table(find(analysis)?.table_named(&name)?)
    })
}

/// The one table with a signal.
///
/// # Safety
///
/// `signal` must be null or a text that ends with a zero byte.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_analysis_table_with(
    analysis: *const OhmicAnalysis,
    signal: *const c_char,
) -> *const OhmicTable {
    guard_or(null(), || {
        // SAFETY: as promised for `signal`.
        let signal = unsafe { needed_text(signal, "the name of the signal") }?;
        give_table(find(analysis)?.table_with(&signal)?)
    })
}

/// How many results of `.meas` there are.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_analysis_measurement_count(analysis: *const OhmicAnalysis) -> usize {
    guard_or(0, || Ok(find(analysis)?.get().measurements.len()))
}

/// A result of `.meas` by its number.
///
/// # Safety
///
/// `name` and `value` must be null or room for a pointer and a number.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_analysis_measurement(
    analysis: *const OhmicAnalysis,
    index: usize,
    name: *mut *const c_char,
    value: *mut f64,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `name`.
        let mut name = unsafe { Out::new(name, "the place for the name") }?;
        // SAFETY: as promised for `value`.
        let mut value = unsafe { Out::new(value, "the place for the value") }?;
        let analysis = find(analysis)?;
        let measured = at(&analysis.get().measurements, index, "measurement")?;
        name.set(analysis.results.texts.give(&measured.name));
        value.set(measured.value.as_ref().copied().unwrap_or(f64::NAN));
        Ok(())
    })
}

/// A result of `.meas` by its name.
///
/// # Safety
///
/// `name` must be null or a text that ends with a zero byte, and `value` null or room for a number.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_analysis_measurement_named(
    analysis: *const OhmicAnalysis,
    name: *const c_char,
    value: *mut f64,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `name`.
        let name = unsafe { needed_text(name, "the name of the measurement") }?;
        // SAFETY: as promised for `value`.
        let mut value = unsafe { Out::new(value, "the place for the value") }?;
        value.set(find(analysis)?.measured(&name)?);
        Ok(())
    })
}

/// How many texts the models have written.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_analysis_output_count(analysis: *const OhmicAnalysis) -> usize {
    guard_or(0, || Ok(find(analysis)?.get().written.len()))
}

/// A text that a model has written.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_analysis_output(
    analysis: *const OhmicAnalysis,
    index: usize,
) -> *const c_char {
    analysis_text(analysis, |analysis| Ok(at(&analysis.written, index, "text")?.as_str()))
}

/// How many results of `.four` there are.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_analysis_fourier_count(analysis: *const OhmicAnalysis) -> usize {
    guard_or(0, || Ok(find(analysis)?.get().fourier.len()))
}

/// The signal of a result of `.four`.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_analysis_fourier_signal(
    analysis: *const OhmicAnalysis,
    index: usize,
) -> *const c_char {
    analysis_text(analysis, |analysis| Ok(harmonics(analysis, index)?.signal.as_str()))
}

/// The single values of a result of `.four`.
///
/// # Safety
///
/// The last three must be null or room for a number.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_analysis_fourier(
    analysis: *const OhmicAnalysis,
    index: usize,
    frequency: *mut f64,
    dc: *mut f64,
    distortion: *mut f64,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `frequency`.
        let mut frequency = unsafe { Out::new(frequency, "the place for the frequency") }?;
        // SAFETY: as promised for `dc`.
        let mut dc = unsafe { Out::new(dc, "the place for the mean value") }?;
        // SAFETY: as promised for `distortion`.
        let mut distortion = unsafe { Out::new(distortion, "the place for the distortion") }?;
        let analysis = find(analysis)?;
        let found = harmonics(analysis.get(), index)?;
        frequency.set(found.frequency);
        dc.set(found.dc);
        distortion.set(found.distortion);
        Ok(())
    })
}

/// The harmonics of a result of `.four`.
///
/// # Safety
///
/// The last four must be null or room for a pointer or a number.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_analysis_fourier_harmonics(
    analysis: *const OhmicAnalysis,
    index: usize,
    frequencies: *mut *const f64,
    magnitudes: *mut *const f64,
    phases: *mut *const f64,
    count: *mut usize,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `frequencies`.
        let mut frequencies = unsafe { Out::new(frequencies, "the place for the frequencies") }?;
        // SAFETY: as promised for `magnitudes`.
        let mut magnitudes = unsafe { Out::new(magnitudes, "the place for the magnitudes") }?;
        // SAFETY: as promised for `phases`.
        let mut phases = unsafe { Out::new(phases, "the place for the phases") }?;
        // SAFETY: as promised for `count`.
        let mut count = unsafe { Out::new(count, "the place for the number") }?;
        let analysis = find(analysis)?;
        let found = harmonics(analysis.get(), index)?;
        frequencies.set(found.frequencies.as_ptr());
        magnitudes.set(found.magnitudes.as_ptr());
        phases.set(found.phases.as_ptr());
        count.set(found.frequencies.len());
        Ok(())
    })
}
