//! Outputs of small signals that are computed, and the parts that the elements
//! have in the noise.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::PathBuf;

use num_complex::Complex64;
use ohmic_base::{CancelToken, Diagnostic};
use ohmic_results::{MemorySink, Run, Silent, Table};
use ohmic_session::Session;

/// An amplifier with a pole at 1 kHz before its input.
const AMPLIFIER: &str = "Vdd d 0 5\nV1 a 0 dc 1 ac 1\nR1 a g 1k\nC1 g 0 {1u/(2*pi)}\n\
    M1 o g 0 0 mm w=10u l=1u\n.model mm nmos(kp=1e-4 vto=0.7)\nRl d o 1k";

fn load(body: &str) -> (Session, Vec<Diagnostic>) {
    let text = format!("test\n{body}\n.end\n");
    let (session, loaded) = Session::parse(PathBuf::from("test.cir"), text, &[]);
    (session.unwrap_or_else(|| panic!("{body}\n{:?}", loaded.diagnostics)), loaded.diagnostics)
}

/// The tables of the first analysis.
fn run(body: &str) -> Vec<Table> {
    let (mut session, _) = load(body);
    let analysis = session.analyses()[0].clone();
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    session.run(&analysis, &mut run).unwrap();
    sink.into_tables()
}

fn warnings(body: &str) -> Vec<String> {
    load(body).1.into_iter().map(|warning| warning.message).collect()
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let index = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[index.unwrap_or_else(|| panic!("no `{name}`"))]
}

#[track_caller]
fn close(found: f64, expected: f64, tolerance: f64) {
    assert!((found / expected - 1.0).abs() < tolerance, "{found}, not {expected}");
}

#[test]
fn expressions_of_small_signals_are_complex() {
    // At 1 kHz the pole gives a half with 45 degrees; 3e-4 S and 1 kOhm a gain of -0.3.
    let (input, gm) = (Complex64::new(0.5, -0.5), 3e-4);
    let real = Complex64::from;
    let expected = [
        ("@m1[gm]", real(gm)),
        ("@m1[gm]*2", real(2.0 * gm)),
        ("@m1[gm]*v(g)", gm * input),
        ("v(g)^2", input * input),
        ("v(o)/v(g)", real(-0.3)),
        ("db(v(o)/v(g))", real(20.0 * 0.3f64.log10())),
        ("vdb(o)-vdb(g)", real(20.0 * 0.3f64.log10())),
        ("ph(v(g)/v(a))", real(-std::f64::consts::FRAC_PI_4)),
        ("2*vm(o,g)", real(2.0 * 1.3 * input.norm())),
        ("im(v(g))+im(v1)", real(-0.5 + 1e-3 * (1.0 - input).norm())),
        ("v(a)/i(v1)", -1.0 / (1e-3 * (1.0 - input))),
    ];
    let names: Vec<&str> = expected.iter().map(|(name, _)| *name).collect();
    let body = format!("{AMPLIFIER}\n.ac lin 1 1k 1k\n.print ac {}", names.join(" "));
    let table = &run(&body)[0];
    for (name, expected) in expected {
        let &[re, im] = column(table, name).as_chunks().0.first().unwrap();
        let found = Complex64::new(re, im);
        assert!((found - expected).norm() < 1e-7 * (1.0 + expected.norm()), "{name}: {found}");
    }
}

#[test]
fn functions_of_the_dialects_take_parts_of_small_signals() {
    // The input is 0.5 - 0.5j, and the output -0.3 times that.
    let decibels = 20.0 * 0.3f64.log10();
    for (dialect, outputs) in [
        (
            "pspice",
            &[
                ("m(v(g))", 0.5f64.sqrt()),
                ("p(v(g))", -std::f64::consts::FRAC_PI_4),
                ("r(v(g))", 0.5),
                ("img(v(g))", -0.5),
                ("db(v(o)/v(g))", decibels),
            ][..],
        ),
        ("hspice", &[("db(v(o)/v(g))", decibels), ("db(@m1[gm]*1)", 20.0 * 3e-4f64.log10())]),
    ] {
        let names: Vec<&str> = outputs.iter().map(|(name, _)| *name).collect();
        let request = format!(".ac lin 1 1k 1k\n.print ac {}", names.join(" "));
        let table = &run(&format!(".options dialect={dialect}\n{AMPLIFIER}\n{request}"))[0];
        for (name, expected) in outputs {
            let found = column(table, name);
            assert!((found[0] - expected).abs() < 1e-5 && found[1] == 0.0, "{name}: {found:?}");
        }
    }
}

#[test]
fn decibels_of_hspice_keep_the_sign_of_a_real_number() {
    let body = ".options dialect=hspice\nV1 a 0 -10\nR1 a 0 1\n.op\n.save db(v(a)*1) db(v(a)+10)";
    let table = &run(body)[0];
    assert_eq!(column(table, "db(v(a)*1)"), [-20.0]);
    assert_eq!(column(table, "db(v(a)+10)"), [0.0]);
}

#[test]
fn what_small_signals_do_not_have_is_left_out_with_a_warning() {
    let analyses = ".op\n.ac lin 1 1k 1k\n.noise v(o) v1 lin 1 1k 1k";
    for (output, message) in [
        (".print ac max(v(g),1)", "a function of real numbers has no meaning for small signals"),
        (".print ac v(g)*time", "the time has no meaning for small signals"),
        (".print ac @m1[nix]*2", "there is no `nix` of a device `m1`"),
        (".print noise v(g)*2", "`.noise` has no voltages and currents"),
    ] {
        let found = warnings(&format!("{AMPLIFIER}\n{analyses}\n{output}"));
        assert!(matches!(&found[..], [one] if one.contains(message)), "{output}: {found:?}");
    }
    // Without the name of an analysis it is for those that have it.
    let body = format!("{AMPLIFIER}\n.ac lin 1 1k 1k\n.op\n.save max(v(g),1) v(g)");
    assert!(warnings(&body).is_empty());
    assert!(run(&body)[0].info.variables.iter().all(|variable| !variable.name.contains("max")));
}

#[test]
fn an_element_cannot_read_a_quantity_of_a_device() {
    let text = format!("test\n{AMPLIFIER}\nB1 x 0 v=@m1[gm]*2\nR9 x 0 1\n.op\n.end\n");
    let (session, loaded) = Session::parse(PathBuf::from("test.cir"), text, &[]);
    assert!(session.is_none());
    let message = "an element cannot depend on a quantity of a device";
    assert!(loaded.diagnostics.iter().any(|error| error.message == message));
}

#[test]
fn quantities_multiply_in_operating_points_and_sweeps() {
    let body = format!("{AMPLIFIER}\n.dc v1 1 2 1\n.print dc @m1[gm]*2 @m1[id]/v(g)");
    let table = &run(&body)[0];
    for (row, drive) in [0.3, 1.3].into_iter().enumerate() {
        close(column(table, "@m1[gm]*2")[row], 2e-3 * drive, 1e-6);
        close(column(table, "@m1[id]/v(g)")[row], 5e-4 * drive * drive / (0.7 + drive), 1e-6);
    }
}

#[test]
fn distortion_and_noise_have_them_too() {
    let source = "V1 a 0 dc 1 ac 1";
    let body = AMPLIFIER.replace(source, &format!("{source} distof1 1m"));
    let tables = run(&format!("{body}\n.disto lin 1 1k 1k\n.save 2*v(o) @m1[gm]*2 all"));
    let second = &tables[0];
    close(column(second, "2*v(o)")[0], 2.0 * column(second, "v(o)")[0], 1e-12);
    close(column(second, "@m1[gm]*2")[0], 6e-4, 1e-6);
    let tables = run(&format!("{body}\n.noise v(o) v1 lin 2 1k 2k\n.save @m1[gm]*2 all"));
    assert_eq!(tables.len(), 2);
    tables.iter().for_each(|table| close(column(table, "@m1[gm]*2")[0], 6e-4, 1e-6));
}

/// Every device with noise of its own.
const NOISY: &str = "Vdd d 0 5\nV1 a 0 dc 1 ac 1\nR1 a g 1k\nM1 o g 0 0 mm w=10u l=1u\n\
    .model mm nmos(kp=1e-4 vto=0.7 kf=1e-26 af=1 rd=10)\nRl d o 1k\nQ1 c b 0 qq\n\
    .model qq npn(rb=100 kf=1e-15)\nRb o b 10k\nRc d c 1k\nD1 c 0 dd\n.model dd d(is=1e-15 rs=1)\n\
    X1 o sub\n.subckt sub a\nR1 a 0 100k\n.ends";

#[test]
fn elements_and_mechanisms_have_their_part_of_the_noise() {
    let tables = run(&format!("{NOISY}\n.noise v(o) v1 lin 5 1k 3k 2"));
    // What ngspice 47 shows for the same circuit at 1 kHz and 3 kHz.
    assert_eq!(tables[0].columns[0], [1e3, 2e3, 3e3]);
    for (name, expected) in [
        ("onoise_spectrum", [1.519_225e-8, 9.460_744e-9]),
        ("onoise_r1", [1.101_445e-9; 2]),
        ("onoise_r1_thermal", [1.101_445e-9; 2]),
        ("onoise_x1.r1", [3.671_484e-10; 2]),
        ("onoise_d1_id", [6.924_367e-17; 2]),
        ("onoise_q1", [1.174_536e-10, 1.167_061e-10]),
        ("onoise_q1_1overf", [1.620_291e-11, 9.354_754e-12]),
        ("onoise_q1_ib", [9.171_982e-12; 2]),
        ("onoise_q1_ic", [1.610_010e-11; 2]),
        ("onoise_q1_rb", [1.148_454e-10; 2]),
        ("onoise_m1", [1.465_074e-8, 8.564_189e-9]),
        ("onoise_m1_1overf", [1.455_844e-8, 8.405_318e-9]),
        ("onoise_m1_id", [1.641_937e-9; 2]),
        ("onoise_m1_rd", [3.671_509e-19; 2]),
    ] {
        let found = column(&tables[0], name);
        close(found[0], expected[0], 2e-6);
        close(found[2], expected[1], 2e-6);
    }
    let elements = ["r1", "rl", "rb", "rc", "x1.r1", "d1", "q1", "m1"];
    for (table, prefix) in [(0, "onoise"), (1, "onoise_total"), (1, "inoise_total")] {
        let whole = if table == 0 { "onoise_spectrum" } else { prefix };
        let parts = elements.map(|name| column(&tables[table], &format!("{prefix}_{name}"))[0]);
        let sum: f64 = parts.iter().map(|part| part * part).sum();
        close(sum.sqrt(), column(&tables[table], whole)[0], 1e-12);
    }
}

#[test]
fn the_interval_thins_out_the_rows_but_not_the_totals() {
    let noise = |count: &str| run(&format!("{NOISY}\n.noise v(o) v1 lin 5 1k 3k {count}"));
    let (plain, all, some) = (noise(""), noise("1"), noise("4"));
    assert_eq!(noise("0"), plain);
    assert_eq!(plain[0].info.variables.len(), 3);
    assert_eq!([&plain, &all, &some].map(|tables| tables[0].rows()), [5, 5, 2]);
    assert_eq!(all[1], some[1]);
    assert_eq!(plain[1].columns[0], all[1].columns[0]);
}

#[test]
fn an_element_with_the_name_of_a_mechanism_keeps_its_column() {
    let body = "V1 a 0 ac 1\nR1 a b 1k\nR1_thermal b 0 1k\n.noise v(b) v1 lin 1 1k 1k 1";
    let table = &run(body)[0];
    let is_it = |name: &&str| *name == "onoise_r1_thermal";
    let names: Vec<&str> = table.info.variables.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(names.iter().filter(|name| is_it(name)).count(), 1);
    assert!(names.contains(&"onoise_r1_thermal_thermal"));
}

#[test]
fn parts_of_the_noise_are_outputs_and_values_of_measurements() {
    let analysis = "V1 a 0 ac 1\nR1 a b 1k\nX1 b sub\n.subckt sub a\nR1 a 0 1k\n.ends\n\
        .noise v(b) v1 lin 3 1k 3k 1";
    let outputs = ".print noise onoise_r1 onoise_r1_thermal onoise_r.x1.r1 onoise_total_x1.r1";
    let (session, found) = load(&format!("{analysis}\n{outputs}"));
    assert!(found.is_empty(), "{found:?}");
    let saves: Vec<&str> = session.deck().saves.iter().map(|save| save.signal.as_str()).collect();
    let expected = ["onoise_r1", "onoise_r1_thermal", "onoise_x1.r1", "onoise_total_x1.r1"];
    assert_eq!(saves, expected);
    let found = warnings(&format!("{analysis}\n.print noise onoise_r7"));
    assert!(found[0].contains("no node `onoise_r7`"), "{found:?}");

    let (session, found) = load(&format!("{analysis}\n.meas noise n param='2*onoise_total_r1'"));
    assert!(found.is_empty(), "{found:?}");
    let tables = run(analysis);
    let (values, _) = session.measure(&tables);
    let expected = 2.0 * column(&tables[1], "onoise_total_r1")[0];
    close(*values[0].value.as_ref().unwrap(), expected, 1e-12);
}

#[test]
fn a_computed_output_can_have_a_name() {
    let tables = run(&format!(
        "{AMPLIFIER}\n.op\n.print op twice=par('v(d)*2') par('v(d)+1') other = par('v(d)-1')"
    ));
    for (name, expected) in [("twice", 10.0), ("v(d)+1", 6.0), ("other", 4.0)] {
        close(column(&tables[0], name)[0], expected, 1e-9);
    }
}
