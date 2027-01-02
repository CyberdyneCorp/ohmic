//! Rows while a run computes them.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

mod common;

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use common::*;
use ohmic_capi::*;

const PULSE: &str = "A filter
V1 in  0   dc 0 ac 1 pulse(0 5 0 1u 1u 1m 2m)
R1 in  out 1k
C1 out 0   1u
.tran 10u 8m
.ac dec 5 1 10k
.meas tran half when v(out)=2.5
.four 500 v(out)
";

/// What a function for rows has got, and when it stops.
#[derive(Default)]
struct Seen {
    tables: Vec<Table>,
    ended: usize,
    most: usize,
    calls: usize,
    stop_after: Option<usize>,
    thread: Option<std::thread::ThreadId>,
}

#[derive(Default)]
struct Table {
    name: String,
    is_complex: bool,
    signals: Vec<String>,
    units: Vec<String>,
    rows: usize,
    values: Vec<f64>,
}

unsafe extern "C" fn take(rows: *const OhmicRows, user: *mut c_void) -> i32 {
    // SAFETY: the tests pass a `Seen` that lives longer than the call.
    let seen = unsafe { &mut *user.cast::<Seen>() };
    let rows = record(rows);
    seen.calls += 1;
    seen.thread = Some(std::thread::current().id());
    match rows.event {
        1 => seen.tables.push(Table {
            name: text(rows.name),
            is_complex: rows.is_complex == 1,
            signals: texts(rows.signals, rows.signal_count),
            units: texts(rows.units, rows.signal_count),
            ..Table::default()
        }),
        2 => {
            let table = seen.tables.last_mut().unwrap();
            assert_eq!(rows.first, table.rows);
            table.rows += rows.count;
            seen.most = seen.most.max(rows.count);
            let width = rows.signal_count * if table.is_complex { 2 } else { 1 };
            table.values.extend(array(rows.values, rows.count * width));
        }
        3 => {
            assert_eq!((rows.first, rows.count), (seen.tables.last().unwrap().rows, 0));
            seen.ended += 1;
        }
        other => panic!("the event {other}"),
    }
    assert_eq!(rows.table + 1, seen.tables.len());
    i32::from(seen.stop_after.is_some_and(|most| seen.calls >= most))
}

fn rows_options(seen: &mut Seen) -> OhmicRowsOptions {
    let user = (&raw mut *seen).cast();
    OhmicRowsOptions { function: Some(take), user, ..zeroed!(OhmicRowsOptions) }
}

fn run_rows(
    circuit: *const OhmicCircuit,
    options: &OhmicRunOptions,
    rows: &OhmicRowsOptions,
) -> (i32, *mut OhmicResults) {
    let mut results = null_mut();
    let status = c!(ohmic_circuit_run_rows(
        circuit,
        null(),
        &raw const *options,
        &raw const *rows,
        &raw mut results
    ));
    (status, results)
}

/// The numbers of a table as rows, as a function gets them.
fn in_rows(table: *const OhmicTable) -> Vec<f64> {
    let count = ohmic_table_signal_count(table);
    let names: Vec<_> = (0..count).map(|at| text(ohmic_table_signal_name(table, at))).collect();
    let is_complex = ohmic_table_is_complex(table) == 1;
    let column = |name: &String| {
        if is_complex { complex(table, name).unwrap() } else { real(table, name).unwrap() }
    };
    let columns: Vec<_> = names.iter().map(column).collect();
    let width = if is_complex { 2 } else { 1 };
    let row = |row: usize| columns.iter().flat_map(move |all| &all[row * width..][..width]);
    (0..ohmic_table_row_count(table)).flat_map(row).copied().collect()
}

#[test]
fn every_row_comes_once_and_is_that_of_an_ordinary_run() {
    let circuit = load(PULSE);
    let expected = run(circuit, None);
    for block_rows in [0, 7] {
        let mut seen = Seen::default();
        let rows = OhmicRowsOptions { block_rows, ..rows_options(&mut seen) };
        let (status, results) = run_rows(circuit, &run_options(), &rows);
        assert_eq!(status, OK, "{}", error());
        assert_eq!(seen.thread, Some(std::thread::current().id()));
        assert_eq!((seen.tables.len(), seen.ended), (2, 2));
        assert!(block_rows == 0 || seen.most == 7, "{}", seen.most);
        for (index, name) in ["tran", "ac"].into_iter().enumerate() {
            let known = ohmic_analysis_table(analysis(expected, 0, name), 0);
            let table = ohmic_analysis_table(analysis(results, 0, name), 0);
            let got = &seen.tables[index];
            assert_eq!((&*got.name, got.is_complex), (name, name == "ac"));
            assert_eq!(bits(&got.values), bits(&in_rows(known)), "{name}");
            assert_eq!(bits(&in_rows(table)), bits(&in_rows(known)), "{name}");
        }
        assert_eq!(seen.tables[0].signals, ["time", "v(in)", "i(v1)", "v(out)"]);
        assert_eq!(seen.tables[0].units, ["s", "V", "A", "V"]);
        let tran = analysis(results, 0, "tran");
        assert_eq!(ohmic_analysis_measurement_count(tran), 1);
        assert_eq!(ohmic_analysis_fourier_count(tran), 1);
        ohmic_results_free(results);
    }
    ohmic_results_free(expected);
    ohmic_circuit_free(circuit);
}

#[test]
fn a_function_sees_rows_before_the_end_and_can_stop() {
    let circuit = load(ENDLESS);
    let mut seen = Seen { stop_after: Some(5), ..Seen::default() };
    let began = Instant::now();
    let (status, results) = run_rows(circuit, &run_options(), &rows_options(&mut seen));
    assert_eq!(status, STOPPED, "{}", error());
    assert!(began.elapsed() < Duration::from_secs(20));
    assert_eq!((seen.calls, seen.ended), (5, 0));
    // The rows so far are in the results, perhaps with some more.
    let table = table(results);
    assert_eq!(ohmic_table_is_complete(table), 0);
    let got = &seen.tables[0].values;
    assert!(!got.is_empty());
    assert_eq!(bits(&in_rows(table)[..got.len()]), bits(got));
    ohmic_results_free(results);

    // A stop handle does the same.
    let stop = stop_handle();
    assert_eq!(ohmic_stop_request(stop), OK);
    let options = OhmicRunOptions { stop, ..run_options() };
    let mut seen = Seen::default();
    assert_eq!(run_rows(circuit, &options, &rows_options(&mut seen)), (STOPPED, null_mut()));
    assert_eq!(seen.calls, 0);
    ohmic_stop_free(stop);
    ohmic_circuit_free(circuit);
}

#[test]
fn signals_are_chosen_and_tables_left_out() {
    let circuit = load(PULSE);
    let expected = run(circuit, Some("tran"));
    let signals = [c"v(out)".as_ptr(), c"v(nowhere)".as_ptr()];
    let options = OhmicRunOptions { signals: signals.as_ptr(), signal_count: 2, ..run_options() };
    let mut seen = Seen::default();
    let rows = OhmicRowsOptions { discard: 1, ..rows_options(&mut seen) };
    let (status, results) = run_rows(circuit, &options, &rows);
    assert_eq!(status, OK, "{}", error());
    assert_eq!(seen.tables[0].signals, ["time", "v(out)"]);
    let said = messages(ohmic_results_messages(results));
    assert!(said.iter().any(|text| text.contains("no result has the signal `v(nowhere)`")));
    // `.meas` and `.four` still have their values.
    let value = |results| {
        let mut value = 0.0;
        let tran = analysis(results, 0, "tran");
        let place = &raw mut value;
        assert_eq!(c!(ohmic_analysis_measurement_named(tran, c"half".as_ptr(), place)), OK);
        assert_eq!(ohmic_analysis_fourier_count(tran), 1);
        value.to_bits()
    };
    assert_eq!(value(results), value(expected));
    assert_eq!(ohmic_analysis_table_count(analysis(results, 0, "tran")), 0);
    ohmic_results_free(results);
    ohmic_results_free(expected);
    ohmic_circuit_free(circuit);
}

#[test]
fn a_raw_file_gets_the_rows() {
    let circuit = load("Load\nV1 a 0 5\nR1 a 0 1k\n.dc v1 0 2 1\n");
    let path = written("rows.raw", "something older");
    let raw = c_text(&path);
    let rows =
        OhmicRowsOptions { raw_path: raw.as_ptr(), raw_ascii: 1, ..zeroed!(OhmicRowsOptions) };
    let (status, results) = run_rows(circuit, &run_options(), &rows);
    assert_eq!(status, OK, "{}", error());
    let found = ohmic_results::read_raw(&*std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(found[0].table.rows(), 3);
    assert_eq!(found[0].table.columns[1], real(table(results), "v(a)").unwrap());
    ohmic_results_free(results);

    let nowhere = c"/nowhere/rows.raw".as_ptr();
    let rows = OhmicRowsOptions { raw_path: nowhere, ..rows };
    assert_eq!(run_rows(circuit, &run_options(), &rows), (FILE, null_mut()));
    assert!(error().starts_with("`/nowhere/rows.raw`: "), "{}", error());
    ohmic_circuit_free(circuit);
}

#[test]
fn a_raw_file_never_takes_the_place_of_the_netlist() {
    let netlist = "Load\nV1 a 0 5\nR1 a 0 1k\n.op\n";
    let path = written("rows-own.cir", netlist);
    let (mut circuit, file) = (null_mut(), c_text(&path));
    let place = &raw mut circuit;
    assert_eq!(c!(ohmic_circuit_from_file(file.as_ptr(), null(), place, null_mut())), OK);
    // Also after a change.
    let mut changed = null_mut();
    let place = &raw mut changed;
    assert_eq!(c!(ohmic_circuit_with_analyses(circuit, c".op".as_ptr(), place, null_mut())), OK);
    for circuit in [circuit, changed] {
        for (path, reason) in [(&*path, "would destroy a file"), ("/dev/null", "no ordinary file")]
        {
            let path = c_text(path);
            let rows = OhmicRowsOptions { raw_path: path.as_ptr(), ..zeroed!(OhmicRowsOptions) };
            assert_eq!(run_rows(circuit, &run_options(), &rows), (ARGUMENT, null_mut()));
            assert!(error().contains(reason), "{}", error());
        }
        ohmic_circuit_free(circuit);
    }
    assert_eq!(std::fs::read_to_string(path).unwrap(), netlist);
}

#[test]
fn a_raw_file_never_takes_the_place_of_a_model_or_its_data() {
    let model = "`include \"rows-own.inc\"\nmodule part(a, b); inout a, b; electrical a, b;\n\
                 analog I(a, b) <+ V(a, b) / `OHMS;\nendmodule\n";
    let memory = "module rom(output reg q); reg m [0:1];\n\
                  initial begin $readmemh(\"rows-own.hex\", m); q = m[0]; end\nendmodule\n";
    let netlist = "Files\n.hdl \"rows-own.va\"\n.hdl \"rows-own.v\"\n.model mine part\nV1 a 0 5\n\
                   N1 a 0 mine\nN2 q rom\nR1 q 0 1k\n.op\n";
    let inputs = [
        ("rows-own.va", model),
        ("rows-own.inc", "`include \"disciplines.vams\"\n`define OHMS 1000\n"),
        ("rows-own.v", memory),
        ("rows-own.hex", "1\n0\n"),
    ];
    let paths = inputs.map(|(name, content)| (written(name, content), content));
    let file = c_text(&written("rows-models.cir", netlist));
    let mut circuit = null_mut();
    let place = &raw mut circuit;
    let status = c!(ohmic_circuit_from_file(file.as_ptr(), null(), place, null_mut()));
    assert_eq!(status, OK, "{}", error());
    for (path, content) in paths {
        let raw = c_text(&path);
        let rows = OhmicRowsOptions { raw_path: raw.as_ptr(), ..zeroed!(OhmicRowsOptions) };
        assert_eq!(run_rows(circuit, &run_options(), &rows), (ARGUMENT, null_mut()), "{path}");
        assert!(error().contains("would destroy a file"), "{}", error());
        assert_eq!(std::fs::read_to_string(path).unwrap(), content);
    }
    ohmic_circuit_free(circuit);
}

#[test]
fn rows_of_several_points_are_refused() {
    let circuit = load("Load\n.param r=1k\nV1 a 0 5\nR1 a 0 {r}\n.op\n.step param r 1 3 1\n");
    let rows = zeroed!(OhmicRowsOptions);
    let (status, results) = run_rows(circuit, &run_options(), &rows);
    assert_eq!((status, results), (ARGUMENT, null_mut()), "{}", error());
    ohmic_circuit_free(circuit);
}
