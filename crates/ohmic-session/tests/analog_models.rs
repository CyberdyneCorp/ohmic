//! Analog code models. The numbers are those of ngspice 47, except where a
//! comment says why they differ.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::Path;

use ohmic_base::CancelToken;
use ohmic_results::{Table, interpolate};
use ohmic_session::{BatchSettings, Session};

/// Runs the first analysis of a netlist that lies beside `files/analog`.
fn attempt(text: &str) -> Result<Table, String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files/analog/deck.cir");
    let (session, loaded) = Session::parse(path, format!("models\n{text}\n.end\n"), &[]);
    let session = session.ok_or_else(|| format!("{:?}", loaded.diagnostics))?;
    let cancel = CancelToken::default();
    let mut points =
        session.run_all(&BatchSettings::new(&cancel)).map_err(|error| error.to_string())?;
    let mut analysis = points.remove(0).analyses.remove(0);
    match analysis.error.take() {
        Some(error) => Err(error.to_string()),
        None => Ok(analysis.tables.remove(0)),
    }
}

fn run(text: &str) -> Table {
    attempt(text).unwrap()
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let found = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[found.unwrap_or_else(|| panic!("no `{name}`"))]
}

/// Compares a column with pairs of a place on the first one and a value.
#[track_caller]
fn assert_values(table: &Table, name: &str, expected: &[(f64, f64)], tolerance: f64) {
    for &(place, value) in expected {
        let found = interpolate(&table.columns[0], column(table, name), place).unwrap();
        assert!(
            (found - value).abs() <= tolerance * value.abs().max(1e-3),
            "{name} at {place}: {found} instead of {value}"
        );
    }
}

const DIODES: &str = "v1 a 0 0
a1 %gd a 0 whole
.model whole sidiode(roff=1000 ron=0.7 rrev=0.2 vfwd=1 vrev=10 revepsilon=0.2 epsilon=0.2
+ ilimit=7 revilimit=7)";

#[test]
fn simple_diode() {
    let table = run(&format!("{DIODES}\n.dc v1 -13 13 0.05"));
    let below = [(-10.1, 0.135_075), (-4.0, 0.004), (0.5, -5e-4), (1.05, -0.009_972_32)];
    assert_values(&table, "i(v1)", &below, 1e-4);
    // ngspice has 2.55501 A at 3 V, as its slope drops where the bend begins.
    // The manual asks for a slope without a jump.
    assert_values(&table, "i(v1)", &[(3.0, -2.601_23), (13.0, -6.900_39)], 1e-4);
}

#[test]
fn potentiometer() {
    let table = run("v1 t 0 5
a1 t w 0 linear
.model linear potentiometer(position=0.25 r=1k)
v2 s 0 5
a2 0 x s curved
.model curved potentiometer(position=0.3 r=1k log=true log_multiplier=2)
.dc v1 4 5 1");
    assert_values(&table, "v(w)", &[(4.0, 3.0)], 1e-9);
    assert_values(&table, "i(v1)", &[(4.0, -4e-3)], 1e-9);
    let share = 10.0_f64.powf(-0.6);
    assert_values(&table, "v(x)", &[(4.0, 5.0 * share)], 1e-9);
}

const MEMRISTOR: &str = "v1 b 0 dc 0 ac 1 sin(0 3 1)
a1 %gd b 0 slow
.model slow memristor(rmin=1k rmax=10k rinit=7k alpha=500 beta=2e4 vt=1.6)
v2 c 0 pwl(0 0 1m 1 1 1 1.001 -3 3 -3)
a2 %gd c 0 fast
.model fast memristor(rmin=1k rmax=10k rinit=5k alpha=1000 beta=3e3 vt=1.5)";

#[test]
fn memristor() {
    let table = run(&format!("{MEMRISTOR}\n.tran 1m 3 0 1m"));
    let (voltage, current) = (column(&table, "v(c)"), column(&table, "i(v2)"));
    let times = column(&table, "time");
    for (time, ohms) in [(0.1, 5099.6), (0.7, 5699.6), (1.5, 3003.0), (2.9, 1000.0)] {
        let found =
            [voltage, current].map(|values| interpolate(times, values, time).unwrap()).to_vec();
        let found = -found[0] / found[1];
        assert!((found - ohms).abs() < 2e-3 * ohms, "{found} instead of {ohms} at {time}");
    }
    // The first turn takes the resistance to its upper end, 10 kiloohm.
    let voltage = 3.0 * (0.8 * std::f64::consts::PI).sin();
    assert_values(&table, "i(v1)", &[(0.4, -voltage / 1e4)], 2e-3);
}

/// Small signals see the resistance that it starts with.
#[test]
fn memristor_for_small_signals() {
    let table = run(&format!("{MEMRISTOR}\n.ac lin 1 1k 1k"));
    assert_values(&table, "i(v1)", &[(1e3, -1.0 / 7e3)], 1e-9);
}

#[test]
fn waveforms_in_time() {
    let table = run("a1 %vd([a 0 b 0]) lines
.model lines filesource(file=\"wave.txt\")
a2 %v([c d]) steps
.model steps filesource(file=\"wave.txt\" amplstep=true amplscale=[2 3] amploffset=[1 -1]
+ timescale=0.5 timeoffset=1)
a3 g wave
.model wave pwlts(x_array=[1 2 3 5] y_array=[1 2 0 1] input_domain=0.2)
a4 h flat
.model flat pwlts(x_array=[1 2 3 5] y_array=[1 2 0 1] limit=true input_domain=0.05
+ fraction=false)
r1 a b 1k
r2 c d 1k
r3 g h 1k
.tran 10m 7");
    let lines = [(1.3, 1.3), (2.7, -0.1), (3.0, -1.0), (5.0, 3.6)];
    assert_values(&table, "v(a)", &lines, 1e-6);
    assert_values(&table, "v(b)", &[(1.3, 13.0), (2.7, 9.5), (4.0, 5.0)], 1e-6);
    assert_values(&table, "v(c)", &[(1.9, 3.0), (2.1, 5.0), (2.7, -1.0), (3.5, 1.0)], 1e-6);
    // Before the first time and after the last one ngspice has the values of the
    // second line and zeros.
    assert_values(&table, "v(a)", &[(0.0, 1.0), (7.0, 6.0)], 1e-9);
    assert_values(&table, "v(c)", &[(0.0, 3.0), (7.0, 13.0)], 1e-9);
    let rounded = [(0.5, 0.5), (1.9, 1.862_41), (2.0, 1.85), (3.0, 0.125), (7.0, 2.0)];
    assert_values(&table, "v(g)", &rounded, 2e-3);
    assert_values(&table, "v(h)", &[(0.5, 1.0), (2.0, 1.9625), (5.0, 0.993_75), (7.0, 1.0)], 2e-3);
}

const TABLES: &str = "v1 x 0 2 ac 1
v2 y 0 0.5
a1 x y %v o flat
.model flat table2d(file=\"table2.txt\" offset=1 gain=2)
v3 p 0 0.3
v4 q 0 0.6
a2 p q y %v s deep
.model deep table3d(file=\"table3.txt\")
r1 o s 1k";

#[test]
fn tables_with_two_and_three_inputs() {
    let table = run(&format!("{TABLES}\n.dc v1 -2 11 0.5"));
    let expected =
        [(-2.0, -3.088), (0.5, -0.600_75), (3.5, 23.4677), (8.0, 133.932), (11.0, 166.252)];
    assert_values(&table, "v(o)", &expected, 1e-5);
    let table = run(&format!("{TABLES}\n.dc v2 -0.5 5 0.25"));
    let expected = [(-0.5, -1.651_23), (0.25, -1.989_04), (1.5, -3.678_08), (5.0, -7.056_15)];
    assert_values(&table, "v(s)", &expected, 1e-5);
}

/// ngspice has 8.27033, the slope of a smoother curve than its output follows.
#[test]
fn the_slope_of_a_table_fits_its_values() {
    let small = run(&format!("{TABLES}\n.ac lin 1 1 1"));
    let large = run(&format!("{TABLES}\n.dc v1 1.9 2.1 0.2"));
    let output = column(&large, "v(o)");
    let slope = (output[1] - output[0]) / 0.2;
    assert_values(&small, "v(o)", &[(1.0, slope), (1.0, 8.742_75)], 1e-6);
}

const FILTERS: &str = "v1 a 0 dc 2 ac 1
a1 a o1 cartesian
.model cartesian xfer(table=[1 1 0 10 0.5 0.5 100 0 1] r_i=true)
a2 a %i o2 usual
.model usual xfer(table=[1 1 0 10 0.5 0.5 100 0 1])
a3 a o3 measured
.model measured xfer(file=\"filter.s2p\" span=9 offset=3)
r1 o1 o3 1k
r2 o2 0 2";

#[test]
fn a_response_from_a_table() {
    let table = run(&format!("{FILTERS}\n.ac dec 10 0.1 1000"));
    let real = |place: f64, node: &str| {
        let row = table.columns[0].iter().position(|at| (at - place).abs() < 1e-3 * place);
        column(&table, &format!("v({node})"))[row.unwrap()]
    };
    for (node, place, expected) in [
        ("o1", 0.1, 1.0),
        ("o1", 1.995_26, 0.944_708),
        ("o1", 31.6228, 0.379_873),
        ("o1", 1000.0, 0.0),
        ("o2", 10.0, -2.118_43),
        // The file has kilohertz, which ngspice takes for hertz.
        ("o3", 1.0, 0.492_404),
        ("o3", 10.0, 0.657_785),
        ("o3", 100.0, 0.086_602_5),
    ] {
        let found = real(place, node);
        assert!((found - expected).abs() < 1e-5, "{node} at {place}: {found}, not {expected}");
    }
    let table = run(&format!("{FILTERS}\n.dc v1 2 3 1"));
    assert_values(&table, "v(o1)", &[(2.0, 2.0)], 1e-9);
    let error = attempt(&format!("{FILTERS}\n.tran 1 10")).unwrap_err();
    assert!(error.contains("`a1` is given by its response"), "{error}");
}

const AMPLIFIER: &str = "v1 a 0 dc 0.1 ac 1
rs a in 10k
a1 %gd in 0 %g out amplifier
.model amplifier ota(gm=1m rout=100k rin=1meg en=31n enk=100 in_noise=20p ink=2k incm=3p
+ incmk=500)
rl out 0 20k
* another one, silent, at the same input
a2 %gd in 0 %g 0 quiet
.model quiet ota(rin=1meg)";

#[test]
fn transconductance_amplifier() {
    let table = run(&format!("{AMPLIFIER}\n.dc v1 0.1 0.2 0.1"));
    assert_values(&table, "v(in)", &[(0.1, 0.098_039_2)], 1e-5);
    assert_values(&table, "v(out)", &[(0.1, -1.633_99)], 1e-5);
    let noise = [(1.0, 1.466_88e-4), (100.0, 1.504_303e-5), (1e5, 3.383_259e-6)];
    let silent = AMPLIFIER.replace("incmk=500", "noise_programmatic=false");
    for (text, expected) in [(AMPLIFIER, &noise[..]), (&silent, &[(1.0, 2.109_191e-7)])] {
        let table = run(&format!("{text}\n.noise v(out) v1 dec 1 1 100k"));
        let found = column(&table, "onoise_spectrum");
        for (place, value) in expected {
            let row = table.columns[0].iter().position(|at| (at / place - 1.0).abs() < 1e-6);
            assert!((found[row.unwrap()] / value - 1.0).abs() < 1e-5, "{found:?} at {place}");
        }
    }
}

/// The output is that of an accepted time before the last one, whatever the steps.
#[test]
fn earlier_states() {
    let deck = "v1 a 0 dc 1 ac 1 pwl(0 1 10 11)
a0 a o0 now
.model now astate(astate_no=0)
a1 a o1 last
.model last astate
a3 a o3 third
.model third astate(astate_no=3)
r1 o0 o1 1k
r3 o3 0 1k";
    let table = run(&format!("{deck}\n.tran 1 5"));
    let input = column(&table, "v(a)");
    assert_eq!(input, column(&table, "v(o0)"));
    for (node, steps) in [("v(o1)", 1), ("v(o3)", 3)] {
        let output = column(&table, node);
        assert!(output[..steps].iter().all(|value| (value - 1.0).abs() < 1e-9), "{output:?}");
        for (row, value) in output.iter().enumerate().skip(steps) {
            assert!((value - input[row - steps]).abs() < 1e-9, "{node}: {value} in row {row}");
        }
    }
    let table = run(&format!("{deck}\n.ac lin 1 1 1"));
    assert_values(&table, "v(o3)", &[(1.0, 1.0)], 1e-9);
}

#[test]
fn models_without_a_periodic_state_are_named() {
    for (model, reason) in [
        ("a1 a o m\n.model m astate", "`astate`, `delay`"),
        ("a1 %gd a o m\n.model m memristor", "`memristor`"),
        ("a1 a o m\n.model m xfer(table=[1 0 0])", "`a1` is given by its response"),
    ] {
        for analysis in [".pss 1k 0 o 64 5", ".hb 1k 5"] {
            let deck = format!("v1 a 0 sin(0 1 1k)\n{model}\nr1 o 0 1k\n{analysis}");
            let error = attempt(&deck).unwrap_err();
            assert!(error.contains(reason), "{error}");
        }
    }
    let table = run("v1 a 0 sin(0 1 1k)\na1 %gd a o m\n.model m sidiode(ron=10 roff=1meg)
r1 o 0 1k\n.pss 1k 0 o 64 5");
    let peak = column(&table, "v(o)").iter().copied().fold(0.0, f64::max);
    assert!((peak - 1.0 / 1.01).abs() < 1e-3, "{peak}");
}

#[test]
fn mistakes_name_the_model() {
    for (model, reason) in [
        ("a1 a o m\n.model m astate(astate_no=4)", "`astate_no` is 0, 1, 2 or 3, not 4"),
        ("a1 a o m\n.model m xfer", "needs either `table` or `file`"),
        ("a1 [o] m\n.model m filesource(file=\"nothing.txt\")", "nothing.txt"),
        ("a1 a a o m\n.model m table2d(file=\"wave.txt\")", "the file `wave.txt`"),
        ("a1 %gd a 0 %g o m\n.model m ota(rout=0)", "`rout` is 0"),
        ("a1 %gd a o m\n.model m memristor(rinit=1)", "must rise"),
        ("a1 o m\n.model m pwlts(x_array=[-1 1] y_array=[0 1])", "must not be negative"),
    ] {
        let error = attempt(&format!("v1 a 0 1\n{model}\nr1 o 0 1k\n.op")).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
}
