//! The code models `tline`, `cpline`, `mlin`, `cpmlin` and `msopen` in whole
//! circuits. Where a comment says so, the numbers come from ngspice 47.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimError};
use ohmic_results::{Table, interpolate};
use ohmic_session::{BatchSettings, Session};

/// Volts squared per hertz and ohm, at 27 °C.
const THERMAL: f64 = 4.0 * 1.380_649e-23 * 300.15;
const LIGHT_SPEED: f64 = 299_792_458.0;

const ONE: &str = "\
V1 s 0 dc 1 ac 1 pulse(0 1 1n 10p 10p 5n 1)
Rs s a 50
Rl b 0 100
A1 %hd(a 0) %hd(b 0) %vd(a 0) %vd(b 0) m
";
const TWO: &str = "\
V1 s 0 dc 1 ac 1 pulse(0 1 1n 10p 10p 5n 1)
Rs s p1 50
R2 p2 0 100
R3 p3 0 70
R4 p4 0 30
A1 %hd(p1 0) %hd(p2 0) %hd(p3 0) %hd(p4 0) %vd(p1 0) %vd(p2 0) %vd(p3 0) %vd(p4 0) m
";

/// Loads a netlist without its title and end, with the messages of all warnings.
fn load(text: &str) -> Result<(Session, Vec<String>), Vec<String>> {
    let text = format!("strips\n{text}\n.end\n");
    let (session, loaded) = Session::parse("deck.cir".into(), text, &[]);
    let messages: Vec<_> = loaded.diagnostics.iter().map(|found| found.message.clone()).collect();
    match session {
        Some(session) => Ok((session, messages)),
        None => Err(messages),
    }
}

fn try_run(text: &str) -> Result<Table, SimError> {
    let (session, _) = load(text).unwrap_or_else(|found| panic!("{found:?}"));
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    let mut outcome = points.remove(0).analyses.remove(0);
    outcome.error.take().map_or_else(|| Ok(outcome.tables.remove(0)), Err)
}

fn run(text: &str) -> Table {
    try_run(text).unwrap()
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let found = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[found.unwrap_or_else(|| panic!("no `{name}`: {:?}", table.info.variables))]
}

fn at(table: &Table, name: &str, x: f64) -> f64 {
    interpolate(&table.columns[0], column(table, name), x).unwrap()
}

/// The first row of a complex signal.
fn phasor(table: &Table, name: &str) -> Complex64 {
    let column = column(table, name);
    Complex64::new(column[0], column[1])
}

#[track_caller]
fn assert_close(found: f64, expected: f64, tolerance: f64) {
    assert!((found - expected).abs() <= tolerance, "{found} instead of {expected}");
}

/// A circuit, a model, and the parts of some voltages.
type Case<'a> = (&'a str, &'a str, &'a [(&'a str, f64, f64)]);

/// The values of ngspice 47 at 3 GHz.
#[test]
fn small_signals_agree_with_ngspice() {
    let cases: [Case; 3] = [
        (
            ONE,
            "mlin(l=20m w=.6m h=.5m er=9.8 rho=.022u tand=2m)",
            &[("v(a)", 0.65953, -0.02793), ("v(b)", -0.65597, 0.04846)],
        ),
        (
            TWO,
            "cpline(l=20m ze=70 zo=40 ere=6 ero=4)",
            &[
                ("v(p1)", 0.59039, 0.11908),
                ("v(p2)", -0.59092, -0.23043),
                ("v(p3)", -0.04638, 0.14476),
                ("v(p4)", 0.04673, -0.06178),
            ],
        ),
        (
            TWO,
            "cpmlin(l=20m w=1m s=.5m h=1m er=9.8 t=0 model=1 disp=4)",
            &[
                ("v(p1)", 0.65908, 0.00061),
                ("v(p2)", -0.65656, 0.03421),
                ("v(p3)", 0.00378, 0.09663),
                ("v(p4)", -0.00123, -0.03209),
            ],
        ),
    ];
    for (circuit, model, expected) in cases {
        let table = run(&format!("{circuit}.model m {model}\n.ac lin 1 3g 3g"));
        for (name, re, im) in expected {
            let found = phasor(&table, name);
            assert_close(found.re, *re, 1e-4);
            assert_close(found.im, *im, 1e-4);
        }
    }
}

/// A matched line takes away as many decibels as the model says, for small
/// signals and over time. ngspice takes half of them, and none over time.
#[test]
fn an_attenuation_is_that_of_the_model() {
    let circuit = ONE.replace("Rl b 0 100", "Rl b 0 50") + ".model m tline(l=2 z=50 a=3)\n";
    let passed = 0.5 * 10_f64.powf(-6.0 / 20.0);
    let small = run(&format!("{circuit}.ac lin 1 1g 1g"));
    assert_close(phasor(&small, "v(b)").norm(), passed, 1e-9);
    let table = run(&format!("{circuit}.tran 10p 14n"));
    let arrival = 1e-9 + 2.0 / LIGHT_SPEED;
    assert_close(at(&table, "v(b)", arrival - 5e-12), 0.0, 1e-9);
    assert_close(at(&table, "v(b)", arrival + 1e-9), passed, 1e-6);
}

/// Over time a strip is a wire, or a line that is the same at every frequency.
#[test]
fn strips_have_a_delay_when_they_are_asked() {
    let model = |delay| format!(".model m mlin(l=.1 w=.5m tranmodel={delay})\n.tran 5p 4n");
    let wire = run(&format!("{ONE}{}", model(0)));
    assert_close(at(&wire, "v(b)", 1.1e-9), 2.0 / 3.0, 1e-6);
    let line = run(&format!("{ONE}{}", model(1)));
    // The delay over time is that of the phase at a low frequency.
    let matched = ONE.replace("Rs s a 50\n", "Rs s a 1m\n").replace("Rl b 0 100", "Rl b 0 1e9");
    let small =
        run(&format!("{matched}.model m mlin(l=.1 w=.5m tand=0 rho=0)\n.ac lin 1 10meg 10meg"));
    let phase = phasor(&small, "v(b)").inv().re.acos();
    let delay = phase / (std::f64::consts::TAU * 10e6);
    assert_close(at(&line, "v(b)", 1e-9 + delay - 5e-12), 0.0, 1e-9);
    assert!(at(&line, "v(b)", 1.02e-9 + delay) > 0.6);
}

/// The even and the odd wave have their own speed, also over time.
#[test]
fn both_waves_of_a_pair_have_their_speed() {
    let circuit = "\
V1 s 0 pulse(0 2 1n 10p 10p 50n 1)
R1 s p1 70
R2 s p4 70
R3 p2 0 70
R4 p3 0 70
A1 %hd(p1 0) %hd(p2 0) %hd(p3 0) %hd(p4 0) %vd(p1 0) %vd(p2 0) %vd(p3 0) %vd(p4 0) m
.model m cpline(l=.3 ze=70 zo=40 ere=4 ero=3)
.tran 10p 6n";
    let arrival = |table: &Table| {
        let far = column(table, "time").iter().zip(column(table, "v(p2)"));
        far.into_iter().find(|(_, level)| level.abs() > 0.5).map(|(time, _)| time - 1e-9).unwrap()
    };
    let even = run(circuit);
    assert_close(arrival(&even), 0.3 * 2.0 / LIGHT_SPEED, 2e-11);
    assert_close(at(&even, "v(p2)", 5e-9), 1.0, 1e-6);
    let odd = "V2 t 0 pulse(0 -2 1n 10p 10p 50n 1)\n".to_owned()
        + &circuit.replace("R2 s p4 70", "R2 t p4 40").replace(" 70\n", " 40\n");
    let odd = run(&odd);
    assert_close(arrival(&odd), 0.3 * 3_f64.sqrt() / LIGHT_SPEED, 2e-11);
    assert_close(at(&odd, "v(p3)", 5e-9), -1.0, 1e-6);
}

#[test]
fn a_ring_of_strips_has_an_operating_point() {
    let mut circuit = "V1 s 0 1\nRs s a 50\nRb b 0 50\nRc c 0 50\nRd d 0 50\n".to_owned();
    for (index, (near, far)) in [("a", "b"), ("b", "c"), ("c", "d"), ("d", "a")].iter().enumerate()
    {
        circuit += &format!("A{index} %hd({near} 0) %hd({far} 0) %vd({near} 0) %vd({far} 0) m\n");
    }
    let table = run(&format!("{circuit}.model m mlin(tranmodel=1)\n.op"));
    for name in ["v(a)", "v(b)", "v(c)", "v(d)"] {
        assert_close(column(&table, name)[0], 0.25, 1e-9);
    }
}

/// A loop of wires leaves open how the current divides, but not the voltages.
#[test]
fn a_ring_of_strips_without_a_delay_works_over_time() {
    let mut circuit = "V1 s 0 dc 1 sin(1 1 1g)\nRs s a 50\nRb b 0 50\nRc c 0 50\n".to_owned();
    for (index, (near, far)) in [("a", "b"), ("b", "c"), ("c", "a")].iter().enumerate() {
        circuit += &format!("A{index} %hd({near} 0) %hd({far} 0) %vd({near} 0) %vd({far} 0) m\n");
    }
    circuit += ".model m mlin()\n";
    let table = run(&format!("{circuit}.tran 1p 0.25n"));
    for name in ["v(a)", "v(b)", "v(c)"] {
        assert_close(at(&table, name, 0.25e-9), 2.0 / 3.0, 1e-6);
    }
    for model in ["mlin()", "mlin(tranmodel=1)"] {
        let circuit = circuit.replace("mlin()", model);
        let table = run(&format!("{circuit}.hb 1g 3"));
        assert_close(column(&table, "v(b)")[0], 1.0 / 3.0, 1e-6);
    }
}

/// Everything at one temperature has the noise of the real part of its impedance.
#[test]
fn strips_in_equilibrium_have_thermal_noise() {
    let lossy = "w=.6m h=.5m er=9.8 rho=1u tand=20m l=50m";
    for (circuit, node, model) in [
        (ONE, "a", "tline(l=1 z=70 a=3)".to_owned()),
        (ONE, "a", format!("mlin({lossy})")),
        (TWO, "p1", "cpline(l=1 ae=3 ao=5 ze=70 zo=40)".to_owned()),
        (TWO, "p1", format!("cpmlin({lossy} s=.3m)")),
    ] {
        let circuit = circuit.replace("V1 s 0 dc 1 ac 1", &format!("I1 0 {node} ac 1\nV1 s 0"));
        let run =
            |analysis: &str| run(&format!("{circuit}.model m {model}\n{analysis} lin 1 2.2g 2.2g"));
        let impedance = phasor(&run(".ac"), &format!("v({node})")).re;
        let noise = run(&format!(".noise v({node}) I1"));
        let density = column(&noise, "onoise_spectrum")[0].powi(2);
        assert_close(density / (THERMAL * impedance), 1.0, 1e-6);
    }
}

/// The end of a strip is a capacitance, here with the value of ngspice 47.
#[test]
fn an_open_end_is_a_capacitance() {
    let circuit =
        "I1 0 a ac 1\nR1 a 0 1e9\nA1 %gd(a 0) m\n.model m msopen(w=1m h=.5m er=9.8 t=10u)";
    let table = run(&format!("{circuit}\n.ac lin 1 20g 20g"));
    let capacitance = phasor(&table, "v(a)").inv().im / (std::f64::consts::TAU * 20e9);
    // ngspice takes 120 pi ohms for the vacuum instead of 376.73.
    assert_close(capacitance * 1e15, 48.898 * 1.000_692, 0.002);
}

#[test]
fn periodic_analyses_know_strips() {
    let circuit = ONE.replace("pulse(0 1 1n 10p 10p 5n 1)", "sin(0 1 1g)");
    let deck = |analysis: &str| format!("{circuit}.model m mlin(l=20m tranmodel=1)\n{analysis}");
    let small = run(&deck(".ac lin 1 1g 1g"));
    let large = run(&deck(".hb 1g 3"));
    let row = 2;
    let found = Complex64::new(column(&large, "v(b)")[row], column(&large, "v(b)")[row + 1]);
    assert_close(found.norm(), phasor(&small, "v(b)").norm(), 1e-6);
    // A delay sends `.pss` to harmonic balance. Its first table has a period of the waveform.
    let period = run(&deck(".pss 1g 10n b 64 3"));
    let peak = column(&period, "v(b)").iter().fold(0.0, |most, value: &f64| value.abs().max(most));
    assert_close(peak, found.norm(), 2e-3);
}

#[test]
fn mistakes_are_named() {
    for (circuit, model, expected) in [
        (ONE, "mlin(model=1)", "no formulas for one strip at rest"),
        (ONE, "mlin(disp=7)", "`disp` is a whole number from 0 to 6, not 7"),
        (ONE, "mlin(er=0.5)", "it is at least 1"),
        (ONE, "mlin(w=0)", "greater than zero"),
        (ONE, "mlin(t=-1u)", "must not be negative"),
        // The formula of the impedance takes the power of a negative number here.
        (ONE, "mlin(er=1.03)", "only for an effective permittivity above 1.021"),
        (TWO, "cpmlin(er=1.03)", "only for an effective permittivity above 1.021"),
        (ONE, "tline(z=0)", "greater than zero"),
        (ONE, "tline(td=1n)", "no parameter `td`"),
        (TWO, "cpmlin(model=2)", "no formulas for two strips"),
    ] {
        let found = load(&format!("{circuit}.model m {model}\n.op")).map(|_| ()).unwrap_err();
        assert!(found[0].contains(expected), "{model}: {found:?}");
    }
    let found = load("R1 a 0 1\nA1 %gd(a 0) m\n.model m msopen(msopen_model=2)\n.op");
    assert!(found.map(|_| ()).unwrap_err()[0].contains("neither the manual"));
    let crossed = ONE.replace("%vd(a 0) %vd(b 0)", "%vd(b 0) %vd(a 0)");
    let found = load(&format!("{crossed}.model m tline()\n.op")).map(|_| ()).unwrap_err();
    assert!(found[0].contains("the same nodes in the same order"), "{found:?}");
}

/// In air there is nothing to disperse, and other formulas know light substrates.
#[test]
fn strips_on_light_substrates_have_an_impedance() {
    for model in ["mlin(er=1)", "mlin(er=1.03 disp=3)", "mlin(er=1.05)"] {
        let table = run(&format!("{ONE}.model m {model}\n.ac lin 3 1g 41g"));
        assert!(column(&table, "v(b)").iter().all(|part| part.is_finite()), "{model}");
    }
}

#[test]
fn what_a_strip_leaves_out_is_reported() {
    let warnings = |text: String| load(&text).map(|(_, warnings)| warnings).unwrap();
    for (delay, analysis, expected) in [
        (0, ".tran 1p 1n", Some("a wire without a delay")),
        (1, ".tran 1p 1n", Some("no losses")),
        (0, ".pss 1g 10n b 64 3", Some("a wire without a delay")),
        (0, ".ac lin 1 1g 1g", None),
    ] {
        let found = warnings(format!("{ONE}.model m mlin(tranmodel={delay})\n{analysis}"));
        assert_eq!(found.len(), usize::from(expected.is_some()), "{found:?}");
        assert!(expected.is_none_or(|expected| found[0].contains(expected)), "{found:?}");
    }
    let found = warnings(format!("{TWO}.model m cpmlin(disp=2)\n.ac lin 1 1g 1g"));
    assert!(found[0].contains("the same at every frequency"), "{found:?}");
    let end = "R1 a 0 1\nA1 %gd(a 0) m\n.model m msopen()\n.tran 1p 1n";
    assert!(warnings(end.to_owned())[0].contains("no capacitance"));
}
