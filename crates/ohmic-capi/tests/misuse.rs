//! Mistakes in calls are errors and do no harm.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

mod common;

use std::ptr::{null, null_mut, without_provenance_mut};

use common::*;
use ohmic_capi::*;

const LOAD: &str = "Load\n.param r=1k\nV1 a 0 5\nR1 a 0 {r}\n.op\n.meas op level find v(a)\n";

/// Calls every function that takes a handle with this one, and checks that it refuses.
fn refuses_circuit(circuit: *mut OhmicCircuit, reason: &str) {
    let refused = |status: i32| {
        assert_eq!((status, &*error()), (ARGUMENT, reason));
        let mut value = 0.0;
        // The next refusal has to set the text again.
        assert_ne!(c!(ohmic_parse_number(c"x".as_ptr(), &raw mut value)), OK);
    };
    assert!(ohmic_circuit_title(circuit).is_null());
    refused(ohmic_error_status());
    assert!(ohmic_circuit_dialect(circuit).is_null());
    refused(ohmic_error_status());
    assert_eq!(ohmic_circuit_analysis_count(circuit), 0);
    refused(ohmic_error_status());
    assert!(ohmic_circuit_analysis_name(circuit, 0).is_null());
    refused(ohmic_error_status());
    assert_eq!(ohmic_circuit_parameter_count(circuit), 0);
    refused(ohmic_error_status());
    let (mut name, mut value) = (null(), 0.0);
    refused(c!(ohmic_circuit_parameter(circuit, 0, &raw mut name, &raw mut value)));
    let (mut changed, mut results, mut live) = (null_mut(), null_mut(), null_mut());
    let place = &raw mut changed;
    refused(c!(ohmic_circuit_with_values(circuit, null(), 0, place, null_mut())));
    refused(c!(ohmic_circuit_with_analyses(circuit, c".op".as_ptr(), place, null_mut())));
    let place = &raw mut results;
    refused(c!(ohmic_circuit_run(circuit, null(), null(), place)));
    refused(c!(ohmic_circuit_sweep(circuit, null(), 0, null(), null(), place)));
    let (names, one) = ([c"r".as_ptr()], 1.0);
    refused(c!(ohmic_circuit_sweep_points(
        circuit,
        names.as_ptr(),
        1,
        &raw const one,
        1,
        null(),
        null(),
        place
    )));
    refused(c!(ohmic_circuit_live(circuit, null(), null(), &raw mut live, null_mut())));
    assert!(changed.is_null() && results.is_null() && live.is_null());
}

#[test]
fn a_circuit_that_is_none() {
    refuses_circuit(null_mut(), "the circuit is null");
    let circuit = load(LOAD);
    ohmic_circuit_free(circuit);
    let reason = "the circuit was freed, or never was one";
    refuses_circuit(circuit, reason);
    // Twice is once too often, but no more than that.
    ohmic_circuit_free(circuit);
    assert_eq!(error(), reason);
    refuses_circuit(without_provenance_mut(12345), reason);
    refuses_circuit(without_provenance_mut(usize::MAX), reason);
    // The address of something else.
    let mut other = [0u64; 4];
    refuses_circuit((&raw mut other).cast(), reason);

    let stop = stop_handle();
    refuses_circuit(
        stop.cast(),
        "expected a handle of the kind `circuit`, but this one is of the kind `stop handle`",
    );
    ohmic_circuit_free(stop.cast());
    // It is still there.
    assert_eq!(ohmic_stop_request(stop), OK);
    ohmic_stop_free(stop);
    assert_eq!(ohmic_stop_request(stop), ARGUMENT);
}

#[test]
fn parts_end_with_their_results() {
    let circuit = load(LOAD);
    let results = run(circuit, None);
    let op = ohmic_results_analysis(results, 0, 0);
    let table = ohmic_analysis_table(op, 0);
    let said = ohmic_results_messages(results);
    // Asking again gives the same.
    assert_eq!(analysis(results, 0, "op"), op);
    assert_eq!(ohmic_analysis_table(op, 0), table);
    assert_eq!(ohmic_results_messages(results), said);

    ohmic_messages_free(said.cast_mut());
    assert_eq!(error(), "this list of messages belongs to results and is freed with them");
    assert_eq!(ohmic_messages_count(said), 0);

    ohmic_results_free(results);
    assert!(ohmic_analysis_name(op).is_null());
    assert_eq!(error(), "the analysis was freed, or never was one");
    assert!(ohmic_table_name(table).is_null());
    assert_eq!(error(), "the table was freed, or never was one");
    assert!(ohmic_messages_text(said, 0).is_null());
    assert_eq!(error(), "the list of messages was freed, or never was one");
    assert_eq!(ohmic_results_point_count(results), 0);
    assert_eq!(error(), "the set of results was freed, or never was one");
    ohmic_circuit_free(circuit);
}

#[test]
fn null_can_be_freed() {
    let mut value = 0.0;
    assert_ne!(c!(ohmic_parse_number(c"x".as_ptr(), &raw mut value)), OK);
    ohmic_circuit_free(null_mut());
    ohmic_results_free(null_mut());
    ohmic_messages_free(null_mut());
    ohmic_live_free(null_mut());
    ohmic_stop_free(null_mut());
    ohmic_specification_free(null_mut());
    ohmic_verification_free(null_mut());
    ohmic_ranking_free(null_mut());
    ohmic_fault_report_free(null_mut());
    ohmic_comparison_free(null_mut());
    ohmic_extraction_free(null_mut());
    assert_eq!(error(), "`x` is not a number", "freeing null is no error");
}

#[test]
fn places_and_texts_that_are_null() {
    let circuit = load(LOAD);
    let results = run(circuit, None);
    let (op, table) = (ohmic_results_analysis(results, 0, 0), table(results));
    let refused = |status: i32, what: &str| {
        assert_eq!((status, error()), (ARGUMENT, format!("{what} is null")));
    };
    let mut made = null_mut();
    let place = &raw mut made;
    refused(c!(ohmic_circuit_from_text(null(), null(), place, null_mut())), "the netlist");
    refused(c!(ohmic_circuit_from_file(null(), null(), place, null_mut())), "the path");
    let text = c"x\n".as_ptr();
    let what = "the place for the circuit";
    refused(c!(ohmic_circuit_from_text(text, null(), null_mut(), null_mut())), what);
    refused(
        c!(ohmic_circuit_run(circuit, null(), null(), null_mut())),
        "the place for the results",
    );
    refused(c!(ohmic_stop_new(null_mut())), "the place for the stop handle");
    refused(c!(ohmic_parse_number(null(), null_mut())), "the text");
    refused(c!(ohmic_parse_number(c"1".as_ptr(), null_mut())), "the place for the value");
    let (mut values, mut rows, mut value) = (null(), 0, 0.0);
    let signal = c"v(a)".as_ptr();
    let what = "the place for the number of rows";
    refused(c!(ohmic_table_real(table, signal, &raw mut values, null_mut())), what);
    let what = "the place for the values";
    refused(c!(ohmic_table_scale(table, null_mut(), &raw mut rows)), what);
    let what = "the name of the signal";
    refused(c!(ohmic_table_complex(table, null(), &raw mut values, &raw mut rows)), what);
    assert!(c!(ohmic_table_unit(table, null())).is_null());
    refused(ohmic_error_status(), what);
    let what = "the name of the measurement";
    refused(c!(ohmic_analysis_measurement_named(op, null(), &raw mut value)), what);
    let what = "the place for the name";
    refused(c!(ohmic_analysis_measurement(op, 0, null_mut(), &raw mut value)), what);
    refused(c!(ohmic_results_value(results, 0, 0, null_mut(), &raw mut value)), what);
    refused(c!(ohmic_circuit_parameter(circuit, 0, null_mut(), &raw mut value)), what);
    assert!(c!(ohmic_results_analysis_named(results, 0, null())).is_null());
    refused(ohmic_error_status(), "the name of the analysis");
    let none = OhmicValue { name: null(), value: 1.0 };
    let none = &raw const none;
    refused(c!(ohmic_circuit_with_values(circuit, none, 1, place, null_mut())), "a name");
    refused(
        c!(ohmic_circuit_with_values(circuit, null(), 1, place, null_mut())),
        "the list of values",
    );
    ohmic_results_free(results);
    ohmic_circuit_free(circuit);
}

#[test]
fn numbers_that_are_too_large() {
    let circuit = load(LOAD);
    let results = run(circuit, None);
    let op = ohmic_results_analysis(results, 0, 0);
    let last = |end: &str| {
        assert_eq!(ohmic_error_status(), ARGUMENT);
        assert!(error().ends_with(end), "{}", error());
    };
    assert_eq!(ohmic_results_analysis_count(results, 1), 0);
    last("there is no point 1; they count from 0, and there are 1");
    assert!(ohmic_results_analysis(results, 0, usize::MAX).is_null());
    last("and there are 1");
    assert!(ohmic_results_analysis(results, 9, 0).is_null());
    assert!(ohmic_analysis_table(op, 1).is_null());
    last("there is no table 1; they count from 0, and there are 1");
    assert!(ohmic_table_signal_name(table(results), 99).is_null());
    assert!(ohmic_analysis_output(op, 0).is_null());
    last("there are 0");
    assert!(ohmic_analysis_fourier_signal(op, 0).is_null());
    last("there is no result of .four 0; they count from 0, and there are 0");
    assert!(ohmic_messages_full(ohmic_results_messages(results), 0).is_null());
    assert_eq!(ohmic_messages_line(ohmic_results_messages(results), 0), 0);
    assert!(ohmic_circuit_analysis_name(circuit, 1).is_null());

    let (mut made, one) = (null_mut(), 1.0);
    let (names, place) = ([c"r".as_ptr()], &raw mut made);
    let first = &raw const one;
    let sweep = |names, name_count, points| {
        c!(ohmic_circuit_sweep_points(
            circuit,
            names,
            name_count,
            first,
            points,
            null(),
            null(),
            place
        ))
    };
    assert_eq!(sweep(names.as_ptr(), 1, usize::MAX), ARGUMENT);
    last("cannot have 18446744073709551615 elements");
    assert_eq!(sweep(names.as_ptr(), 1, 0), ARGUMENT);
    last("there are no points");
    assert_eq!(sweep(null(), 0, 1), ARGUMENT);
    last("points need at least one name");
    let axis = OhmicAxis { name: c"r".as_ptr(), values: null(), count: 0 };
    let status = c!(ohmic_circuit_sweep(circuit, &raw const axis, 1, null(), null(), place));
    assert_eq!(status, ARGUMENT);
    last("`r` has no values");
    for value in [f64::NAN, f64::INFINITY] {
        let axis = OhmicAxis { name: c"r".as_ptr(), values: &raw const value, count: 1 };
        let status = c!(ohmic_circuit_sweep(circuit, &raw const axis, 1, null(), null(), place));
        assert_eq!(status, ARGUMENT);
        assert!(error().contains("a value must be finite"), "{}", error());
    }
    ohmic_results_free(results);
    ohmic_circuit_free(circuit);
}

#[test]
fn texts_and_options_that_are_wrong() {
    let mut circuit = null_mut();
    let place = &raw mut circuit;
    let status =
        c!(ohmic_circuit_from_text(c"Load\nR1 a\xff 0 1\n".as_ptr(), null(), place, null_mut()));
    assert_eq!((status, &*error()), (ARGUMENT, "the netlist is not UTF-8 from byte 9 on"));
    let text = c_text(LOAD);
    let options = OhmicLoadOptions { size: 0, ..load_options() };
    let options = &raw const options;
    let status = c!(ohmic_circuit_from_text(text.as_ptr(), options, place, null_mut()));
    assert_eq!(status, ARGUMENT);
    assert!(error().contains("set it to sizeof(ohmic_load_options)"), "{}", error());
    let options = OhmicLoadOptions { path: c"b.cir".as_ptr(), ..load_options() };
    let options = &raw const options;
    let status = c!(ohmic_circuit_from_file(c"a.cir".as_ptr(), options, place, null_mut()));
    assert_eq!(status, ARGUMENT);
    assert!(circuit.is_null());

    let circuit = load(LOAD);
    let stop = stop_handle();
    ohmic_stop_free(stop);
    let options = OhmicRunOptions { stop, ..run_options() };
    assert_eq!(run_with(circuit, None, Some(options)), (ARGUMENT, null_mut()));
    assert_eq!(error(), "the stop handle was freed, or never was one");
    let (status, _) = run_with(circuit, Some(".param r=2"), None);
    assert_eq!(status, ARGUMENT);
    assert!(error().starts_with("`.param r=2` is not an analysis"), "{}", error());
    let (status, _) = run_with(circuit, Some(".tran 1u"), None);
    assert_eq!(status, NETLIST);
    assert!(error().starts_with("<analyses>:1:"), "{}", error());
    let (status, _) = run_with(circuit, Some("ac"), None);
    assert_eq!((status, &*error()), (ARGUMENT, "the netlist has no `.ac` analysis"));
    ohmic_circuit_free(circuit);
}

/// Calls every function of a specification with this one, and checks that it refuses.
fn refuses_specification(specification: *mut OhmicSpecification, reason: &str) {
    let refused = |status: i32| assert_eq!((status, &*error()), (ARGUMENT, reason));
    assert!(ohmic_specification_data_of(specification).is_null());
    refused(ohmic_error_status());
    let (mut verification, mut ranking, mut report) = (null_mut(), null_mut(), null_mut());
    let place = &raw mut verification;
    refused(c!(ohmic_specification_verify(specification, null(), place)));
    refused(c!(ohmic_specification_optimize(specification, null(), place)));
    refused(c!(ohmic_specification_rank(specification, null(), &raw mut ranking)));
    refused(c!(ohmic_specification_faults(specification, null(), &raw mut report)));
    assert!(verification.is_null() && ranking.is_null() && report.is_null());
}

#[test]
fn a_specification_that_is_none() {
    refuses_specification(null_mut(), "the specification is null");
    let reason = "the specification was freed, or never was one";
    refuses_specification(without_provenance_mut(12345), reason);
    written("misuse.cir", LOAD);
    let path = c_text(&written("misuse.spec", ".netlist misuse.cir\n.limit level min=4\n"));
    let mut made = null_mut();
    let place = &raw mut made;
    let status = c!(ohmic_specification_from_file(path.as_ptr(), null(), place, null_mut()));
    assert_eq!(status, OK, "{}", error());
    let nothing = c!(ohmic_specification_verify(made, null(), null_mut()));
    assert_eq!((nothing, &*error()), (ARGUMENT, "the place for the verification is null"));
    ohmic_specification_free(made);
    refuses_specification(made, reason);
}

/// Asks for the data and the messages of null.
fn refuses_null<T, R>(
    data_of: extern "C" fn(*const T) -> *const R,
    messages_of: extern "C" fn(*const T) -> *const OhmicMessages,
    kind: &str,
) {
    assert!(data_of(null()).is_null());
    assert_eq!(error(), format!("the {kind} is null"));
    let mut value = 0.0;
    assert_ne!(c!(ohmic_parse_number(c"x".as_ptr(), &raw mut value)), OK);
    assert!(messages_of(null()).is_null());
    assert_eq!(error(), format!("the {kind} is null"));
}

#[test]
fn records_of_nothing() {
    refuses_null(ohmic_verification_data_of, ohmic_verification_messages, "verification");
    refuses_null(ohmic_ranking_data_of, ohmic_ranking_messages, "ranking");
    refuses_null(ohmic_fault_report_data_of, ohmic_fault_report_messages, "fault report");
    refuses_null(ohmic_comparison_data_of, ohmic_comparison_messages, "comparison");
    refuses_null(ohmic_extraction_data_of, ohmic_extraction_messages, "extraction");
}

/// A program that was compiled with a smaller or a larger struct, or that forgot its size.
#[test]
fn every_struct_of_options_has_its_size() {
    let refused = |size: usize, status: i32, name: &str| {
        let reason = if size < 1000 { "set it to sizeof(" } else { "the header is newer" };
        assert_eq!(status, ARGUMENT, "{name}");
        assert!(error().contains(name) && error().contains(reason), "{}", error());
    };
    let circuit = load(LOAD);
    let mut results = null_mut();
    for size in [0, 8, 1000] {
        let rows = OhmicRowsOptions { size, ..zeroed!(OhmicRowsOptions) };
        let (rows, place) = (&raw const rows, &raw mut results);
        let status = c!(ohmic_circuit_run_rows(circuit, null(), null(), rows, place));
        refused(size, status, "ohmic_rows_options");

        let options = OhmicSpecificationOptions { size, ..zeroed!(OhmicSpecificationOptions) };
        let (options, mut made) = (&raw const options, null_mut());
        let text = c".title x\n".as_ptr();
        let status = c!(ohmic_specification_from_text(text, options, &raw mut made, null_mut()));
        refused(size, status, "ohmic_specification_options");

        let input = OhmicInput { size, path: c"x.gds".as_ptr(), ..zeroed!(OhmicInput) };
        let (input, mut made) = (&raw const input, null_mut());
        let status = c!(ohmic_compare(input, input, null(), &raw mut made, null_mut()));
        refused(size, status, "ohmic_input");

        let input = OhmicInput { path: c"x.gds".as_ptr(), ..zeroed!(OhmicInput) };
        let options = OhmicLayoutOptions { size, ..zeroed!(OhmicLayoutOptions) };
        let (input, options) = (&raw const input, &raw const options);
        let mut made = null_mut();
        let status = c!(ohmic_extract(input, options, &raw mut made, null_mut()));
        refused(size, status, "ohmic_layout_options");
    }
    let mut made = null_mut();
    let status = c!(ohmic_compare(null(), null(), null(), &raw mut made, null_mut()));
    assert_eq!((status, &*error()), (ARGUMENT, "the layout is null"));
    ohmic_circuit_free(circuit);
}
