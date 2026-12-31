//! Circuits: loading, changing and running them.

use std::ffi::c_char;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::Arc;

use ohmic_base::CancelToken;

use crate::border::{
    OhmicAxis, OhmicLoadOptions, OhmicRunOptions, OhmicValue, Out, Teller, axes, list, needed_text,
    options, text, texts, values,
};
use crate::circuit::{Loading, Made, Source, load};
use crate::failure::{Failure, Outcome, guard, guard_or};
use crate::handles::{
    OhmicCircuit, OhmicLive, OhmicMessages, OhmicResults, OhmicStop, find, free, give,
};
use crate::messages::at;
use crate::request::{combinations, rows};
use crate::run::{Ran, Running};
use crate::work::Watch;

/// The places for a circuit and for messages about it.
struct Places(Out<*mut OhmicCircuit>, Option<Out<*mut OhmicMessages>>);

impl Places {
    /// # Safety
    ///
    /// Both must be null or room for a pointer, for as long as the value lives.
    unsafe fn new(
        circuit: *mut *mut OhmicCircuit,
        messages: *mut *mut OhmicMessages,
    ) -> Outcome<Self> {
        // SAFETY: as promised for `messages`.
        let mut messages = unsafe { Out::maybe(messages, "the place for the messages") }?;
        if let Some(messages) = &mut messages {
            messages.set(null_mut());
        }
        // SAFETY: as promised for `circuit`.
        let mut circuit = unsafe { Out::new(circuit, "the place for the circuit") }?;
        circuit.set(null_mut());
        Ok(Self(circuit, messages))
    }

    fn fill(mut self, (circuit, messages): Made) -> Outcome<()> {
        if let Some(place) = &mut self.1 {
            place.set(give(Arc::new(messages))?);
        }
        self.0.set(give(Arc::new(circuit?))?);
        Ok(())
    }
}

/// The token of a stop handle, or none for null.
fn token(stop: *const OhmicStop) -> Outcome<Option<CancelToken>> {
    if stop.is_null() { Ok(None) } else { find(stop).map(Some) }
}

/// # Safety
///
/// `given` must be as `ohmic_load_options` says in the header.
unsafe fn loading(given: *const OhmicLoadOptions) -> Outcome<Loading> {
    // SAFETY: as promised for the struct.
    let given = unsafe { options(given) }?;
    // SAFETY: as promised for this member.
    let path = unsafe { text(given.path, "`path`") }?;
    // SAFETY: as promised for this member.
    let dialect = unsafe { text(given.dialect, "`dialect`") }?;
    // SAFETY: as promised for these two members.
    let parameters = unsafe { values(given.parameters, given.parameter_count, "`parameters`") }?;
    let watch = Watch { stop: token(given.stop)?, teller: None };
    Ok(Loading { path, dialect, parameters, watch })
}

/// # Safety
///
/// `given` must be as `ohmic_run_options` says in the header. The answer must not outlive the call.
unsafe fn running(given: *const OhmicRunOptions) -> Outcome<Running> {
    // SAFETY: as promised for the struct.
    let given = unsafe { options(given) }?;
    // SAFETY: as promised for these two members.
    let signals = unsafe { texts(given.signals, given.signal_count, "`signals`") }?;
    // SAFETY: as promised for these two members.
    let teller = given.progress.map(|function| unsafe { Teller::new(function, given.user) });
    let watch = Watch { stop: token(given.stop)?, teller };
    Ok(Running { signals, jobs: given.jobs, watch })
}

/// Hands out results, and then says what went wrong with a part of them.
fn hand_out(mut place: Out<*mut OhmicResults>, (results, failure): Ran) -> Outcome<()> {
    place.set(give(Arc::new(results))?);
    failure.map_or(Ok(()), Err)
}

/// # Safety
///
/// `results` must be null or room for a pointer, for as long as the answer lives.
unsafe fn place_for_results(results: *mut *mut OhmicResults) -> Outcome<Out<*mut OhmicResults>> {
    // SAFETY: the caller makes the same promise.
    let mut results = unsafe { Out::new(results, "the place for the results") }?;
    results.set(null_mut());
    Ok(results)
}

/// Reads a netlist from a text.
///
/// # Safety
///
/// `text` must be null or a text that ends with a zero byte, `options` null or as the header says, and the
/// others null or room for a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_circuit_from_text(
    text: *const c_char,
    options: *const OhmicLoadOptions,
    circuit: *mut *mut OhmicCircuit,
    messages: *mut *mut OhmicMessages,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for these.
        let places = unsafe { Places::new(circuit, messages) }?;
        // SAFETY: as promised for `text`.
        let text = unsafe { needed_text(text, "the netlist") }?;
        // SAFETY: as promised for `options`.
        let loading = unsafe { loading(options) }?;
        places.fill(load(Source::Text(text), loading))
    })
}

/// Reads a netlist from a file.
///
/// # Safety
///
/// As for [`ohmic_circuit_from_text`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_circuit_from_file(
    path: *const c_char,
    options: *const OhmicLoadOptions,
    circuit: *mut *mut OhmicCircuit,
    messages: *mut *mut OhmicMessages,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for these.
        let places = unsafe { Places::new(circuit, messages) }?;
        // SAFETY: as promised for `path`.
        let path = unsafe { needed_text(path, "the path") }?;
        // SAFETY: as promised for `options`.
        let loading = unsafe { loading(options) }?;
        if loading.path.is_some() {
            return Err(Failure::argument("`path` of the options is for netlists from a text"));
        }
        places.fill(load(Source::File(PathBuf::from(path)), loading))
    })
}

/// Frees a circuit.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_circuit_free(circuit: *mut OhmicCircuit) {
    guard_or((), || free(circuit));
}

/// The first line of the netlist.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_circuit_title(circuit: *const OhmicCircuit) -> *const c_char {
    guard_or(null(), || {
        let circuit = find(circuit)?;
        Ok(circuit.texts.give(&circuit.session.deck().circuit.title))
    })
}

/// The program whose language the netlist is read in.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_circuit_dialect(circuit: *const OhmicCircuit) -> *const c_char {
    guard_or(null(), || {
        let circuit = find(circuit)?;
        Ok(circuit.texts.give(circuit.session.deck().dialect.name()))
    })
}

/// How many analyses the netlist asks for.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_circuit_analysis_count(circuit: *const OhmicCircuit) -> usize {
    guard_or(0, || Ok(find(circuit)?.analyses.len()))
}

/// The name of an analysis of the netlist.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_circuit_analysis_name(
    circuit: *const OhmicCircuit,
    index: usize,
) -> *const c_char {
    guard_or(null(), || {
        let circuit = find(circuit)?;
        Ok(circuit.texts.give(at(&circuit.analyses, index, "analysis")?))
    })
}

/// How many `.param` values there are.
#[unsafe(no_mangle)]
pub extern "C" fn ohmic_circuit_parameter_count(circuit: *const OhmicCircuit) -> usize {
    guard_or(0, || Ok(find(circuit)?.parameters.len()))
}

/// The name and the value of a `.param`.
///
/// # Safety
///
/// `name` and `value` must be null or room for a pointer and a number.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_circuit_parameter(
    circuit: *const OhmicCircuit,
    index: usize,
    name: *mut *const c_char,
    value: *mut f64,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `name`.
        let mut name = unsafe { Out::new(name, "the place for the name") }?;
        // SAFETY: as promised for `value`.
        let mut value = unsafe { Out::new(value, "the place for the value") }?;
        let circuit = find(circuit)?;
        let (known, number) = at(&circuit.parameters, index, "parameter")?;
        name.set(circuit.texts.give(known));
        value.set(*number);
        Ok(())
    })
}

/// A circuit with other values.
///
/// # Safety
///
/// `values` must be null or have `count` elements, each with a name that ends with a zero byte. The
/// others must be null or room for a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_circuit_with_values(
    circuit: *const OhmicCircuit,
    values: *const OhmicValue,
    count: usize,
    changed: *mut *mut OhmicCircuit,
    messages: *mut *mut OhmicMessages,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for these.
        let places = unsafe { Places::new(changed, messages) }?;
        // SAFETY: as promised for `values`.
        let values = unsafe { self::values(values, count, "the list of values") }?;
        places.fill(find(circuit)?.with_values(&values))
    })
}

/// A circuit with other analyses.
///
/// # Safety
///
/// `analyses` must be null or a text that ends with a zero byte. The others must be null or room for a
/// pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_circuit_with_analyses(
    circuit: *const OhmicCircuit,
    analyses: *const c_char,
    changed: *mut *mut OhmicCircuit,
    messages: *mut *mut OhmicMessages,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for these.
        let places = unsafe { Places::new(changed, messages) }?;
        // SAFETY: as promised for `analyses`.
        let analyses = unsafe { needed_text(analyses, "the text of the analyses") }?;
        places.fill(find(circuit)?.with_analyses(&analyses))
    })
}

/// Runs analyses.
///
/// # Safety
///
/// `analyses` must be null or a text that ends with a zero byte, `options` null or as the header says,
/// and `results` null or room for a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_circuit_run(
    circuit: *const OhmicCircuit,
    analyses: *const c_char,
    options: *const OhmicRunOptions,
    results: *mut *mut OhmicResults,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `results`.
        let place = unsafe { place_for_results(results) }?;
        // SAFETY: as promised for `analyses`.
        let analyses = unsafe { text(analyses, "the text of the analyses") }?;
        // SAFETY: as promised for `options`, and the answer goes before this returns.
        let running = unsafe { running(options) }?;
        hand_out(place, find(circuit)?.run(analyses.as_deref(), &running)?)
    })
}

/// Runs analyses for every combination of values.
///
/// # Safety
///
/// As for [`ohmic_circuit_run`]. `axes` must be null or have `axis_count` elements, each with a name
/// that ends with a zero byte and as many values as it says.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_circuit_sweep(
    circuit: *const OhmicCircuit,
    axes: *const OhmicAxis,
    axis_count: usize,
    analyses: *const c_char,
    options: *const OhmicRunOptions,
    results: *mut *mut OhmicResults,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `results`.
        let place = unsafe { place_for_results(results) }?;
        // SAFETY: as promised for `axes`.
        let points = combinations(&unsafe { self::axes(axes, axis_count) }?)?;
        // SAFETY: as promised for `analyses`.
        let analyses = unsafe { text(analyses, "the text of the analyses") }?;
        // SAFETY: as promised for `options`, and the answer goes before this returns.
        let running = unsafe { running(options) }?;
        hand_out(place, find(circuit)?.sweep(&points, analyses.as_deref(), &running)?)
    })
}

/// Runs analyses for a list of points.
///
/// # Safety
///
/// As for [`ohmic_circuit_run`]. `names` must be null or have `name_count` texts that end with a zero
/// byte, and `values` must be null or have `name_count` numbers for each of `point_count` points.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_circuit_sweep_points(
    circuit: *const OhmicCircuit,
    names: *const *const c_char,
    name_count: usize,
    values: *const f64,
    point_count: usize,
    analyses: *const c_char,
    options: *const OhmicRunOptions,
    results: *mut *mut OhmicResults,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `results`.
        let place = unsafe { place_for_results(results) }?;
        // SAFETY: as promised for `names`.
        let names = unsafe { texts(names, name_count, "the list of names") }?;
        let count = name_count.checked_mul(point_count);
        let count = count.ok_or_else(|| Failure::argument("there are too many points"))?;
        // SAFETY: as promised for `values`.
        let values = unsafe { list(values, count, "the list of values") }?;
        // SAFETY: as promised for `analyses`.
        let analyses = unsafe { text(analyses, "the text of the analyses") }?;
        // SAFETY: as promised for `options`, and the answer goes before this returns.
        let running = unsafe { running(options) }?;
        let points = rows(&names, &values)?;
        hand_out(place, find(circuit)?.sweep(&points, analyses.as_deref(), &running)?)
    })
}

/// Begins a transient analysis that waits for the program.
///
/// # Safety
///
/// `tran` must be null or a text that ends with a zero byte, the others null or room for a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ohmic_circuit_live(
    circuit: *const OhmicCircuit,
    tran: *const c_char,
    stop: *const OhmicStop,
    live: *mut *mut OhmicLive,
    start: *mut *mut OhmicResults,
) -> i32 {
    guard(|| {
        // SAFETY: as promised for `start`.
        let mut start = unsafe { Out::maybe(start, "the place for the results") }?;
        if let Some(start) = &mut start {
            start.set(null_mut());
        }
        // SAFETY: as promised for `live`.
        let mut live = unsafe { Out::new(live, "the place for the live analysis") }?;
        live.set(null_mut());
        // SAFETY: as promised for `tran`.
        let tran = unsafe { text(tran, "the text of the analysis") }?;
        let watch = Watch { stop: token(stop)?, teller: None };
        let (begun, results) = find(circuit)?.live(tran.as_deref(), &watch)?;
        live.set(give(Arc::new(begun))?);
        if let Some(start) = &mut start {
            start.set(give(Arc::new(results))?);
        }
        Ok(())
    })
}
