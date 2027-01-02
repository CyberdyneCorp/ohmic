//! Loading, running and reading results through the interface for C.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

mod common;

use std::ffi::{c_char, c_void};
use std::ptr::{null, null_mut};

use common::*;
use ohmic_base::CancelToken;
use ohmic_capi::*;
use ohmic_results::Signal;
use ohmic_session::{BatchSettings, PointOutcome, Session};

/// With everything that a transient analysis can give.
const PULSE: &str = "A filter
.param r=1k c=1u
V1 in  0   dc 0 ac 1 pulse(0 5 0 1u 1u 1m 2m)
R1 in  out {r}
C1 out 0   {c}
.tran 10u 8m
.ac dec 5 1 10k
.meas tran half when v(out)=2.5
.meas tran never when v(out)=9
.four 500 v(out)
";

/// The same netlist run by the library for Rust.
fn in_rust(netlist: &str) -> Vec<PointOutcome> {
    let (session, _) = Session::parse("x.cir".into(), netlist.to_owned(), &[]);
    let cancel = CancelToken::default();
    session.unwrap().run_all(&BatchSettings::new(&cancel)).unwrap()
}

#[test]
fn results_have_the_same_bits_as_in_rust() {
    let expected = in_rust(PULSE).remove(0).analyses;
    let circuit = load(PULSE);
    let results = run(circuit, None);
    // Results do not need the circuit.
    ohmic_circuit_free(circuit);
    assert_eq!(ohmic_results_point_count(results), 1);
    assert_eq!(ohmic_results_analysis_count(results, 0), 2);

    let tran = table(results);
    let known = &expected[0].tables[0];
    assert_eq!(ohmic_table_row_count(tran), known.rows());
    assert_eq!(ohmic_table_signal_count(tran), known.info.variables.len());
    for (index, variable) in known.info.variables.iter().enumerate() {
        let name = text(ohmic_table_signal_name(tran, index));
        assert_eq!(name, variable.name);
        assert_eq!(bits(&real(tran, &name).unwrap()), bits(&known.columns[index]));
    }
    let difference = Signal::resolve(&known.info, "v(in,out)").unwrap().values(known);
    assert_eq!(bits(&real(tran, "V(in, out)").unwrap()), bits(&difference));
    assert_eq!(scale(tran).unwrap(), known.scale().unwrap());

    let ac = ohmic_analysis_table(analysis(results, 0, "ac"), 0);
    let known = &expected[1].tables[0];
    assert_eq!(bits(&complex(ac, "v(out)").unwrap()), bits(known.columns.last().unwrap()));
    let decibels = Signal::resolve(&known.info, "vdb(out)").unwrap().values(known);
    assert_eq!(bits(&real(ac, "vdb(out)").unwrap()), bits(&decibels));
    let difference = Signal::resolve(&known.info, "v(in,out)").unwrap();
    let difference: Vec<f64> =
        (0..known.rows()).flat_map(|row| difference.in_table(known, row)).collect();
    assert_eq!(bits(&complex(ac, "v(in,out)").unwrap()), bits(&difference));
    assert_eq!(scale(ac).unwrap(), known.scale().unwrap());
    assert_eq!(real(ac, "frequency").unwrap(), known.scale().unwrap());
    ohmic_results_free(results);
}

#[test]
fn a_table_tells_what_it_is() {
    let circuit = load(PULSE);
    let results = run(circuit, Some("op\ntran\nac"));
    let of = |name| ohmic_analysis_table(analysis(results, 0, name), 0);
    let facts = |table| {
        (
            text(ohmic_table_name(table)),
            ohmic_table_is_complete(table),
            ohmic_table_is_complex(table),
            ohmic_table_has_scale(table),
        )
    };
    assert_eq!(facts(of("op")), ("op".to_owned(), 1, 0, 0));
    assert_eq!(facts(of("tran")), ("tran".to_owned(), 1, 0, 1));
    assert_eq!(facts(of(".AC")), ("ac".to_owned(), 1, 1, 1));
    let unit = |table, signal| text(c!(ohmic_table_unit(table, c_text(signal).as_ptr())));
    assert_eq!(unit(of("tran"), "v(out)"), "V");
    assert_eq!(unit(of("tran"), "time"), "s");
    assert_eq!(unit(of("tran"), "@r1[i]"), "");
    assert_eq!(unit(of("ac"), "vdb(out)"), "");

    assert_eq!(real(of("op"), "v(out)").unwrap(), [0.0]);
    let refused = scale(of("op")).unwrap_err();
    assert_eq!(refused, "the op results are single values and have no scale");
    let refused = real(of("ac"), "v(out)").unwrap_err();
    assert!(refused.starts_with("`v(out)` is complex: use ohmic_table_complex"), "{refused}");
    let refused = complex(of("tran"), "v(out)").unwrap_err();
    assert_eq!(refused, "`v(out)` is real: use ohmic_table_real");
    assert!(complex(of("ac"), "vm(out)").is_err());
    let refused = real(of("tran"), "v(nowhere)").unwrap_err();
    assert!(refused.contains("there is no `v(nowhere)`"), "{refused}");
    assert!(refused.ends_with("it has time, v(in), i(v1), v(out)"), "{refused}");
    ohmic_results_free(results);
    ohmic_circuit_free(circuit);
}

#[test]
fn numbers_of_one_kind_are_never_given_as_another() {
    let circuit = load(PULSE);
    let results = run(circuit, Some("ac"));
    let ac = table(results);
    // What was asked for before must not change the answer.
    for _ in 0..2 {
        assert!(real(ac, "v(in,out)").unwrap_err().contains("is complex"));
        assert!(real(ac, "").unwrap_err().contains("a signal name is missing"));
        assert!(complex(ac, "v(in,out)").is_ok() && scale(ac).is_ok());
    }
    let expected = ["vdb(out)", "vi(out)", "mag(v(out))"].map(|name| real(ac, name).unwrap());
    ohmic_results_free(results);

    // Parts of complex signals are real, also if they are all that was kept.
    let signals = [c"vdb(out)".as_ptr(), c"vi(out)".as_ptr(), c"mag(v(out))".as_ptr()];
    let options = OhmicRunOptions { signals: signals.as_ptr(), signal_count: 3, ..run_options() };
    let (status, results) = run_with(circuit, Some("ac"), Some(options));
    assert_eq!(status, OK, "{}", error());
    let ac = table(results);
    for (name, expected) in ["vdb(out)", "VI(out)", "mag(v(out))"].iter().zip(&expected) {
        assert_eq!(bits(&real(ac, name).unwrap()), bits(expected), "{name}");
        assert!(complex(ac, name).unwrap_err().ends_with("is real: use ohmic_table_real"));
    }
    ohmic_results_free(results);
    ohmic_circuit_free(circuit);
}

#[test]
fn values_inside_devices_are_computed_once() {
    let circuit = load("Load\n.param r=1k\nV1 a 0 5\nR1 a 0 {r}\n.dc v1 0 5 1\n");
    let results = run(circuit, None);
    let (dc, name) = (table(results), c_text("@r1[i]"));
    let place = || {
        let (mut values, mut rows) = (null(), 0);
        assert_eq!(c!(ohmic_table_real(dc, name.as_ptr(), &raw mut values, &raw mut rows)), OK);
        values
    };
    assert_eq!(place(), place());
    let current = real(dc, "@R1[i]").unwrap();
    assert!((current[5] - 5e-3).abs() < 1e-12, "{current:?}");
    assert!(real(dc, "@r1[nothing]").unwrap_err().contains("there is no `@r1[nothing]`"));
    ohmic_results_free(results);

    // They are not there if only some signals were kept.
    let signals = [c"v(a)".as_ptr()];
    let options = OhmicRunOptions { signals: signals.as_ptr(), signal_count: 1, ..run_options() };
    let (status, results) = run_with(circuit, None, Some(options));
    assert_eq!(status, OK);
    assert_eq!(ohmic_table_signal_count(table(results)), 2);
    assert!(real(table(results), "@r1[i]").is_err());
    ohmic_results_free(results);
    ohmic_circuit_free(circuit);
}

#[test]
fn a_failed_analysis_is_the_reason_for_missing_measurements() {
    let circuit = load("Conflict\nV1 a 0 1\nV2 a 0 2\nR1 a 0 1k\n.op\n.meas op level find v(a)\n");
    let mut results = null_mut();
    let status = c!(ohmic_circuit_run(circuit, null(), null(), &raw mut results));
    assert_eq!(status, SIMULATION, "{}", error());
    let op = analysis(results, 0, "op");
    let mut value = 0.0;
    let status = c!(ohmic_analysis_measurement_named(op, c"level".as_ptr(), &raw mut value));
    assert_eq!(status, NOT_FOUND);
    assert!(error().starts_with("`level` has no value, as `op` did not end: "), "{}", error());
    ohmic_results_free(results);
    ohmic_circuit_free(circuit);
}

#[test]
fn measurements_have_a_value_or_a_reason() {
    let expected = in_rust(PULSE).remove(0).analyses.remove(0);
    let circuit = load(PULSE);
    let results = run(circuit, Some("tran"));
    let tran = analysis(results, 0, "tran");
    assert_eq!(text(ohmic_analysis_name(tran)), "tran");
    assert_eq!(text(ohmic_analysis_error(tran)), "");
    assert_eq!(ohmic_analysis_measurement_count(tran), 2);
    let measured = |index| {
        let (mut name, mut value) = (null(), 0.0);
        let status = c!(ohmic_analysis_measurement(tran, index, &raw mut name, &raw mut value));
        assert_eq!(status, OK);
        (text(name), value)
    };
    let half = *expected.measurements[0].value.as_ref().unwrap();
    assert_eq!(measured(0), ("half".to_owned(), half));
    assert!(measured(1).1.is_nan());

    let named = |name| {
        let mut value = 0.0;
        let name = c_text(name);
        let status = c!(ohmic_analysis_measurement_named(tran, name.as_ptr(), &raw mut value));
        (status, value)
    };
    assert_eq!(named("HALF"), (OK, half));
    assert_eq!(named("never").0, NOT_FOUND);
    assert!(error().starts_with("`never` has no value: "), "{}", error());
    assert_eq!(named("other").0, NOT_FOUND);
    assert_eq!(error(), "there is no measurement `other`; there are: half, never");

    // The missing one is a warning, too.
    let said = messages(ohmic_results_messages(results));
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("warning: tran: measurement `never`: "), "{said:?}");
    ohmic_results_free(results);
    ohmic_circuit_free(circuit);
}

#[test]
fn harmonics_are_those_of_rust() {
    let expected = in_rust(PULSE).remove(0).analyses.remove(0);
    let circuit = load(PULSE);
    let results = run(circuit, Some("tran"));
    let tran = analysis(results, 0, "tran");
    let known = expected.fourier[0].result.as_ref().unwrap();
    assert_eq!(ohmic_analysis_fourier_count(tran), 1);
    assert_eq!(text(ohmic_analysis_fourier_signal(tran, 0)), "v(out)");
    let [mut frequency, mut dc, mut distortion] = [0.0; 3];
    let places = (&raw mut frequency, &raw mut dc, &raw mut distortion);
    assert_eq!(c!(ohmic_analysis_fourier(tran, 0, places.0, places.1, places.2)), OK);
    assert_eq!((frequency, dc), (500.0, known.dc));
    assert_eq!(Some(distortion), known.total_harmonic_distortion());
    let [mut frequencies, mut magnitudes, mut phases] = [null(); 3];
    let mut count = 0;
    let places = (&raw mut frequencies, &raw mut magnitudes, &raw mut phases, &raw mut count);
    let status =
        c!(ohmic_analysis_fourier_harmonics(tran, 0, places.0, places.1, places.2, places.3));
    assert_eq!((status, count), (OK, known.harmonics.len()));
    for (index, harmonic) in known.harmonics.iter().enumerate() {
        assert_eq!(numbers(frequencies, count)[index], harmonic.frequency);
        assert_eq!(numbers(magnitudes, count)[index], harmonic.magnitude);
        assert_eq!(numbers(phases, count)[index], harmonic.phase);
    }
    ohmic_results_free(results);
    ohmic_circuit_free(circuit);
}

#[test]
fn an_analysis_with_several_tables() {
    let circuit =
        load("Noise\nV1 a 0 dc 0 ac 1\nR1 a b 1k\nC1 b 0 1u\n.noise v(b) v1 dec 5 1 1k\n");
    let results = run(circuit, None);
    let noise = analysis(results, 0, "noise");
    assert_eq!(ohmic_analysis_table_count(noise), 2);
    let totals = c!(ohmic_analysis_table_named(noise, c"integrated noise".as_ptr()));
    assert_eq!(text(ohmic_table_name(totals)), "integrated noise");
    assert_eq!(totals, ohmic_analysis_table(noise, 1));
    let density = c!(ohmic_analysis_table_with(noise, c"onoise_spectrum".as_ptr()));
    assert_eq!(density, ohmic_analysis_table(noise, 0));
    assert!(c!(ohmic_analysis_table_with(noise, c"v(q)".as_ptr())).is_null());
    assert_eq!(error(), "no table of `noise` has a signal `v(q)`");
    assert_eq!(ohmic_error_status(), NOT_FOUND);
    assert!(c!(ohmic_analysis_table_named(noise, c"tran".as_ptr())).is_null());
    assert_eq!(error(), "there is no table `tran`; there are: noise, integrated noise");
    ohmic_results_free(results);
    ohmic_circuit_free(circuit);
}

#[test]
fn a_circuit_tells_about_itself_and_gives_others() {
    let circuit = load(PULSE);
    assert_eq!(text(ohmic_circuit_title(circuit)), "A filter");
    assert_eq!(text(ohmic_circuit_dialect(circuit)), "ngspice");
    let names = |circuit| -> Vec<String> {
        let count = ohmic_circuit_analysis_count(circuit);
        (0..count).map(|index| text(ohmic_circuit_analysis_name(circuit, index))).collect()
    };
    assert_eq!(names(circuit), ["tran", "ac"]);
    let parameters = |circuit| -> Vec<(String, f64)> {
        let read = |index| {
            let (mut name, mut value) = (null(), 0.0);
            let status = c!(ohmic_circuit_parameter(circuit, index, &raw mut name, &raw mut value));
            assert_eq!(status, OK);
            (text(name), value)
        };
        (0..ohmic_circuit_parameter_count(circuit)).map(read).collect()
    };
    let given = |r| parameters(r).into_iter().find(|(name, _)| name == "r").unwrap().1;
    assert_eq!(given(circuit), 1e3);

    let with = |values: &[OhmicValue]| {
        let (mut changed, mut said) = (null_mut(), null_mut());
        let (first, count) = (values.as_ptr(), values.len());
        let places = (&raw mut changed, &raw mut said);
        let status = c!(ohmic_circuit_with_values(circuit, first, count, places.0, places.1));
        ohmic_messages_free(said);
        (status, changed)
    };
    let (status, changed) = with(&[OhmicValue { name: c"R".as_ptr(), value: 2e3 }]);
    assert_eq!((status, given(changed), given(circuit)), (OK, 2e3, 1e3));
    ohmic_circuit_free(changed);
    let (status, changed) = with(&[OhmicValue { name: c"r1[r]".as_ptr(), value: 3e3 }]);
    assert_eq!((status, given(changed)), (OK, 1e3));
    let results = run(changed, Some("tran"));
    assert_eq!(real(table(results), "@r1[r]").unwrap()[0], 3e3);
    ohmic_results_free(results);
    ohmic_circuit_free(changed);
    let (status, changed) = with(&[OhmicValue { name: c"q".as_ptr(), value: 1.0 }]);
    assert_eq!((status, changed), (ARGUMENT, null_mut()));
    assert_eq!(error(), "the netlist has no parameter `q`");

    let (mut changed, analyses) = (null_mut(), c"dc v1 0 5 1");
    let place = &raw mut changed;
    let status = c!(ohmic_circuit_with_analyses(circuit, analyses.as_ptr(), place, null_mut()));
    assert_eq!((status, names(changed)), (OK, vec!["dc".to_owned()]));
    ohmic_circuit_free(changed);
    let status = c!(ohmic_circuit_with_analyses(circuit, c"tran".as_ptr(), place, null_mut()));
    assert_eq!((status, changed), (ARGUMENT, null_mut()));
    assert_eq!(error(), "`tran` needs its arguments here, as in `tran 1u 1m`");
    ohmic_circuit_free(circuit);
}

#[test]
fn messages_have_their_place() {
    let netlist = c"Mistakes\nV1 a 0 5\nR1 a 0 1k5\n.op\n.print op v(b)\n";
    let options = OhmicLoadOptions { path: c"wrong.cir".as_ptr(), ..load_options() };
    let (mut circuit, mut said) = (null_mut(), null_mut());
    let places = (&raw mut circuit, &raw mut said);
    let options = &raw const options;
    let status = c!(ohmic_circuit_from_text(netlist.as_ptr(), options, places.0, places.1));
    assert_eq!((status, circuit), (NETLIST, null_mut()));
    let first = (0..ohmic_messages_count(said)).find(|&at| ohmic_messages_severity(said, at) == 2);
    let at = first.unwrap();
    assert_eq!(ohmic_messages_about(said, at), 1);
    assert_eq!(text(ohmic_messages_code(said, at)), "E0202");
    assert_eq!(text(ohmic_messages_text(said, at)), "`1k5` is neither a number nor a parameter");
    assert_eq!(text(ohmic_messages_path(said, at)), "wrong.cir");
    assert_eq!((ohmic_messages_line(said, at), ohmic_messages_column(said, at)), (3, 8));
    assert!(text(ohmic_messages_help(said, at)).starts_with("write `1.5k`"));
    let whole = text(ohmic_messages_full(said, at));
    assert!(whole.starts_with("wrong.cir:3:8: error[E0202]: `1k5` is neither"), "{whole}");
    assert!(error().contains(&whole));
    ohmic_messages_free(said);

    // Warnings alone do not prevent a circuit.
    let netlist = c"Warning\nV1 a 0 5\nR1 a 0 1k\n.op\n.print op v(b)\n";
    let status = c!(ohmic_circuit_from_text(netlist.as_ptr(), null(), places.0, places.1));
    assert_eq!(status, OK, "{}", error());
    assert_eq!(ohmic_messages_severity(said, 0), 1);
    assert!(
        messages(said)[0].starts_with("<netlist>:5:11: warning[W0704]"),
        "{:?}",
        messages(said)
    );
    ohmic_messages_free(said);
    ohmic_circuit_free(circuit);
}

#[test]
fn options_reach_the_netlist() {
    let netlist = c"Load\n.param r=1k\nV1 a 0 5\nR1 a 0 {r}\n.op\n";
    let load = |options: OhmicLoadOptions| {
        let mut circuit = null_mut();
        let (options, place) = (&raw const options, &raw mut circuit);
        let status = c!(ohmic_circuit_from_text(netlist.as_ptr(), options, place, null_mut()));
        (status, circuit)
    };
    let values = [OhmicValue { name: c"r".as_ptr(), value: 5.0 }];
    let dialect = c"pspice".as_ptr();
    let given = OhmicLoadOptions {
        dialect,
        parameters: values.as_ptr(),
        parameter_count: 1,
        ..load_options()
    };
    let (status, circuit) = load(given);
    assert_eq!((status, text(ohmic_circuit_dialect(circuit))), (OK, "pspice".to_owned()));
    let results = run(circuit, None);
    assert_eq!(real(table(results), "i(v1)").unwrap(), [-1.0]);
    ohmic_results_free(results);
    ohmic_circuit_free(circuit);

    let (status, _) = load(OhmicLoadOptions { dialect: c"cobol".as_ptr(), ..load_options() });
    assert_eq!(status, ARGUMENT);
    let values = [OhmicValue { name: c"r1[r]".as_ptr(), value: 5.0 }];
    let given =
        OhmicLoadOptions { parameters: values.as_ptr(), parameter_count: 1, ..load_options() };
    assert_eq!(load(given).0, ARGUMENT);
    assert!(error().contains("which only a circuit that is loaded can change"), "{}", error());
}

#[test]
fn files_and_schematics() {
    let open = |path: &str| {
        let mut circuit = null_mut();
        let path = format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"));
        let place = &raw mut circuit;
        let path = c_text(&path);
        (c!(ohmic_circuit_from_file(path.as_ptr(), null(), place, null_mut())), circuit)
    };
    let (status, circuit) = open("examples/divider.cir");
    assert_eq!(status, OK, "{}", error());
    ohmic_circuit_free(circuit);
    // A drawing with a sheet, a project and a library.
    let (status, circuit) = open("examples/schematics/kicad_preamplifier.kicad_sch");
    assert_eq!(status, OK, "{}", error());
    ohmic_results_free(run(circuit, None));
    ohmic_circuit_free(circuit);
    assert_eq!(open("examples/nothing.cir"), (FILE, null_mut()));
    assert!(error().starts_with("cannot read `"), "{}", error());
}

#[test]
fn a_sweep_has_a_point_for_every_combination() {
    let circuit = load(
        "Load\n.param r=1k v=1\nV1 a 0 {v}\nR1 a 0 {r}\n.op\n.step param v list 1 2\n\
         .meas op current find i(v1)\n",
    );
    let (status, results) = run_with(circuit, None, None);
    assert_eq!((status, results), (ARGUMENT, null_mut()));
    assert!(error().contains("asks for 2 points with `.step`; use ohmic_circuit_sweep"));

    let resistances = [1.0, 2.0, 4.0];
    let axis = OhmicAxis { name: c"r".as_ptr(), values: resistances.as_ptr(), count: 3 };
    let mut results = null_mut();
    let place = &raw mut results;
    let status = c!(ohmic_circuit_sweep(circuit, &raw const axis, 1, null(), null(), place));
    assert_eq!(status, OK, "{}", error());
    assert_eq!(ohmic_results_point_count(results), 6);
    let value = |point, index| {
        let (mut name, mut value) = (null(), 0.0);
        let places = (&raw mut name, &raw mut value);
        let status = c!(ohmic_results_value(results, point, index, places.0, places.1));
        assert_eq!(status, OK, "{}", error());
        (text(name), value)
    };
    for point in 0..6 {
        assert_eq!(ohmic_results_value_count(results, point), 2);
        let values: Vec<_> = (0..2).map(|index| value(point, index)).collect();
        let of = |name: &str| values.iter().find(|(known, _)| known == name).unwrap().1;
        assert_eq!((of("r"), of("v")), (resistances[point % 3], 1.0 + (point / 3) as f64));
        let mut current = 0.0;
        let op = analysis(results, point, "op");
        c!(ohmic_analysis_measurement_named(op, c"current".as_ptr(), &raw mut current));
        assert_eq!(current, -of("v") / of("r"));
        assert_eq!(text(ohmic_results_point_error(results, point)), "");
        assert_eq!(text(ohmic_results_point_name(results, point)), "");
    }
    ohmic_results_free(results);

    let names = [c"r".as_ptr(), c"v".as_ptr()];
    let values = [1.0, 8.0, 2.0, 6.0];
    let (names, first) = (names.as_ptr(), values.as_ptr());
    let status = c!(ohmic_circuit_sweep_points(
        circuit,
        names,
        2,
        first,
        2,
        null(),
        null(),
        &raw mut results
    ));
    assert_eq!(status, OK, "{}", error());
    let current = |point| {
        let op = ohmic_results_analysis(results, point, 0);
        real(ohmic_analysis_table(op, 0), "i(v1)").unwrap()
    };
    assert_eq!(
        (ohmic_results_point_count(results), current(0), current(1)),
        (2, vec![-8.0], vec![-3.0])
    );
    ohmic_results_free(results);
    ohmic_circuit_free(circuit);
}

#[test]
fn a_failed_analysis_leaves_the_others() {
    let circuit = load("Conflict\n.param v=2\nV1 a 0 1\nV2 a 0 {v}\nR1 a 0 1k\n.op\n.tran 1u 1m\n");
    let (status, results) = run_with(circuit, None, None);
    assert_eq!(status, SIMULATION);
    assert!(error().starts_with("op: the circuit has no unique solution"), "{}", error());
    assert!(!results.is_null());
    let failed = text(ohmic_analysis_error(analysis(results, 0, "op")));
    assert!(failed.starts_with("the circuit has no unique solution"), "{failed}");
    ohmic_results_free(results);
    ohmic_circuit_free(circuit);
}

#[test]
fn names_of_alterations_and_text_of_models() {
    let model = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("ohmic-capi-{}.va", std::process::id()));
    std::fs::write(
        &model,
        "`include \"disciplines.vams\"\nmodule talk(p, n); inout p, n; electrical p, n;\n\
         analog begin @(initial_step) $strobe(\"hello\"); I(p, n) <+ V(p, n) / 1k; end\nendmodule\n",
    )
    .unwrap();
    let netlist = c_text(&format!(
        "Talk\n.hdl \"{}\"\nV1 a 0 1\nN1 a 0 t\n.model t talk\n.op\n.alter second\nV1 a 0 2\n",
        model.display()
    ));
    let options = OhmicLoadOptions { dialect: c"hspice".as_ptr(), ..load_options() };
    let (mut circuit, options) = (null_mut(), &raw const options);
    let place = &raw mut circuit;
    let status = c!(ohmic_circuit_from_text(netlist.as_ptr(), options, place, null_mut()));
    assert_eq!(status, OK, "{}", error());
    let mut results = null_mut();
    let status = c!(ohmic_circuit_sweep(circuit, null(), 0, null(), null(), &raw mut results));
    std::fs::remove_file(&model).unwrap();
    assert_eq!(status, OK, "{}", error());
    assert_eq!(ohmic_results_point_count(results), 2);
    assert_eq!(text(ohmic_results_point_name(results, 1)), "second");
    let op = analysis(results, 0, "op");
    assert_eq!(ohmic_analysis_output_count(op), 1);
    assert!(text(ohmic_analysis_output(op, 0)).contains("hello"));
    ohmic_results_free(results);
    ohmic_circuit_free(circuit);
}

/// Counts its calls in what `user` points to, and stops at the third.
unsafe extern "C" fn count_to_three(done: f64, user: *mut c_void) -> i32 {
    assert!((0.0..=1.0).contains(&done));
    let calls = user.cast::<i32>();
    // SAFETY: the test passes a number that nothing else uses during the run.
    let count = unsafe { calls.read() } + 1;
    // SAFETY: as before.
    unsafe { calls.write(count) };
    i32::from(count == 3)
}

#[test]
fn progress_can_stop_a_run_and_keeps_its_rows() {
    let circuit = load(ENDLESS);
    let mut calls = 0;
    let user = (&raw mut calls).cast();
    let options = OhmicRunOptions { progress: Some(count_to_three), user, ..run_options() };
    let (status, results) = run_with(circuit, None, Some(options));
    assert_eq!((status, calls), (STOPPED, 3));
    assert!(ohmic_table_row_count(table(results)) > 0);
    assert_eq!(ohmic_table_is_complete(table(results)), 0);
    assert_eq!(text(ohmic_analysis_error(analysis(results, 0, "tran"))), "cancelled");
    ohmic_results_free(results);

    // The last call says that all is done.
    calls = 0;
    let user = (&raw mut calls).cast();
    let options = OhmicRunOptions { progress: Some(count_to_three), user, ..run_options() };
    let (status, results) = run_with(circuit, Some("op"), Some(options));
    assert_eq!((status, calls), (OK, 1));
    ohmic_results_free(results);
    ohmic_circuit_free(circuit);
}

#[test]
fn signals_that_do_not_exist_are_a_warning() {
    let circuit = load(PULSE);
    let signals: [*const c_char; 2] = [c"v(out)".as_ptr(), c"v(q)".as_ptr()];
    let options =
        OhmicRunOptions { signals: signals.as_ptr(), signal_count: 2, jobs: 1, ..run_options() };
    let (status, results) = run_with(circuit, Some("ac"), Some(options));
    assert_eq!(status, OK);
    let said = ohmic_results_messages(results);
    assert_eq!(messages(said), ["warning: no result has the signal `v(q)`"]);
    assert_eq!(ohmic_messages_about(said, 0), 2);
    assert_eq!(
        (ohmic_messages_line(said, 0), text(ohmic_messages_path(said, 0))),
        (0, String::new())
    );
    ohmic_results_free(results);
    ohmic_circuit_free(circuit);
}

#[test]
fn numbers_and_names() {
    let read = |text| {
        let mut value = 0.0;
        let text = c_text(text);
        (c!(ohmic_parse_number(text.as_ptr(), &raw mut value)), value)
    };
    assert_eq!(read(" 4.7k"), (OK, 4700.0));
    assert_eq!(read("2meg"), (OK, 2e6));
    assert_eq!(read("much").0, ARGUMENT);
    assert_eq!(error(), "`much` is not a number");
    assert_eq!(read("1e999").0, ARGUMENT);
    assert_eq!(text(ohmic_version()), env!("CARGO_PKG_VERSION"));
    assert_eq!(text(ohmic_status_name(NOT_FOUND)), "not found");
    assert_eq!(text(ohmic_status_name(77)), "unknown");
    ohmic_error_clear();
    assert_eq!((ohmic_error_status(), error()), (OK, String::new()));
}
