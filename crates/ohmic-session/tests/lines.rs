//! Transmission lines in whole circuits, compared with their theory. Numbers of
//! ngspice 47 are named as such.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::f64::consts::{PI, TAU};

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimError};
use ohmic_results::{Table, interpolate};
use ohmic_session::{BatchSettings, Session};

/// Boltzmann constant times 4 and the usual 300.15 K.
const THERMAL: f64 = 4.0 * 1.380_649e-23 * 300.15;

/// Loads a netlist without its title and end, or returns what is wrong with it.
fn load(text: &str) -> Result<(Session, Vec<String>), Vec<String>> {
    let text = format!("lines\n{text}\n.end\n");
    let (session, loaded) = Session::parse("deck.cir".into(), text, &[]);
    let messages: Vec<String> =
        loaded.diagnostics.iter().map(|found| found.message.clone()).collect();
    session.map(|session| (session, messages.clone())).ok_or(messages)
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

/// The value of a signal at a place on the scale.
fn at(table: &Table, name: &str, x: f64) -> f64 {
    interpolate(&table.columns[0], column(table, name), x).unwrap()
}

/// The only value of a complex signal.
fn phasor(table: &Table, name: &str) -> Complex64 {
    let values = column(table, name);
    Complex64::new(values[0], values[1])
}

#[track_caller]
fn assert_close(found: f64, expected: f64, tolerance: f64) {
    assert!((found - expected).abs() <= tolerance, "{found} instead of {expected}");
}

/// A line by its totals.
#[derive(Clone, Copy, Debug)]
struct Totals {
    r: f64,
    l: f64,
    g: f64,
    c: f64,
}

impl Totals {
    /// Characteristic impedance and change from end to end.
    fn waves(&self, s: Complex64) -> (Complex64, Complex64) {
        let (z, y) = (self.r + s * self.l, self.g + s * self.c);
        ((z / y).sqrt(), (-(z.sqrt() * y.sqrt())).exp())
    }

    /// Voltages at both ends for a source of 1 V behind `source` ohms.
    fn ends(&self, s: Complex64, source: f64, load: Complex64) -> [Complex64; 2] {
        let (z0, p) = self.waves(s);
        let far = (load - z0) / (load + z0);
        let near = (source - z0) / (source + z0);
        let first = z0 / (z0 + source) / (1.0 - near * far * p * p);
        [first * (1.0 + far * p * p), first * p * (1.0 + far)]
    }
}

/// The inverse Laplace transform by its Fourier series, for smooth functions
/// until `longest`.
fn inverse(transform: impl Fn(Complex64) -> Complex64, time: f64, longest: f64) -> f64 {
    let period = 2.0 * longest;
    let shift = 9.0 / period;
    let sum: f64 = (1..20_000)
        .map(|k| {
            let s = Complex64::new(shift, f64::from(k) * PI / period);
            (transform(s) * Complex64::cis(s.im * time)).re
        })
        .sum();
    (shift * time).exp() / period * (transform(shift.into()).re / 2.0 + sum)
}

/// A pulse of 1 V with edges of 0.5 ns that begin at 0 and 8 ns.
fn pulse(s: Complex64) -> Complex64 {
    let edge = (1.0 - (-0.5e-9 * s).exp()) / (0.5e-9 * s * s);
    edge * (1.0 - (-8e-9 * s).exp())
}

#[test]
fn a_matched_line_only_delays() {
    let table = run("V1 a 0 pwl(0 0 1n 0 1.2n 2)
Rs a b 50
T1 b 0 c 0 z0=50 td=2n
Rl c 0 50
.tran 0.1n 10n");
    for (time, near, far) in [
        (0.9e-9, 0.0, 0.0),
        (1.1e-9, 0.5, 0.0),
        (3e-9, 1.0, 0.0),
        (3.1e-9, 1.0, 0.5),
        (9e-9, 1.0, 1.0),
    ] {
        assert_close(at(&table, "v(b)", time), near, 1e-9);
        assert_close(at(&table, "v(c)", time), far, 1e-9);
    }
    // The edge arrives with its corners.
    let times = &table.columns[0];
    for corner in [3e-9, 3.2e-9] {
        assert!(times.iter().any(|time| (time - corner).abs() < 1e-18), "{corner}");
    }
}

/// Bounces between a source of 10 ohms and loads far above, far below and at a
/// third of the impedance.
#[test]
fn reflections_follow_the_lattice() {
    for (load, reflection) in [(5e10, 1.0), (5e-8, -1.0), (25.0, -1.0 / 3.0)] {
        let table = run(&format!(
            "V1 a 0 pwl(0 0 0.01n 1)
Rs a b 10
T1 b 0 c 0 z0=50 f=1g nl=1
Rl c 0 {load}
.tran 0.1n 12n"
        ));
        let back = (10.0 - 50.0) / (10.0 + 50.0);
        let (mut wave, mut near, mut far) = (50.0 / 60.0, 50.0 / 60.0, 0.0);
        for bounce in 0..6 {
            let time = f64::from(2 * bounce) * 1e-9;
            assert_close(at(&table, "v(b)", time + 0.5e-9), near, 1e-7);
            far += wave * (1.0 + reflection);
            assert_close(at(&table, "v(c)", time + 1.5e-9), far, 1e-7);
            wave *= reflection;
            near += wave * (1.0 + back);
            wave *= back;
        }
    }
}

/// Without losses a wave runs to and fro for ever, also with steps of its own
/// size.
#[test]
fn a_resonator_keeps_ringing() {
    let table = run("I1 0 b exp(0 1m 0 0.3n 1.5n 0.3n)
Rb b 0 1g
T1 b 0 c 0 z0=50 td=5n
Rc c 0 1g
.tran 1n 1u");
    let peak = |from: f64| {
        let points = table.columns[0].iter().zip(column(&table, "v(c)"));
        points
            .filter(|(time, _)| (from..from + 10e-9).contains(*time))
            .fold(0.0, |peak: f64, (_, v)| peak.max(*v))
    };
    let first = peak(0.0);
    assert!(first > 0.08);
    assert_close(peak(0.99e-6), first, 1e-4 * first);
}

/// A line much shorter than the steps, as the inductance of a tank. It rings at
/// the frequency where `omega C = cot(omega T) / Z0`, and does not grow or fade.
#[test]
fn steps_may_be_longer_than_the_delay() {
    let table = run("I1 0 b exp(0 10m 0 0.05n 0.2n 0.05n)
C1 b 0 10p
T1 b 0 0 0 z0=50 td=5p
.tran 100p 40n");
    let points: Vec<(f64, f64)> =
        table.columns[0].iter().copied().zip(column(&table, "v(b)").iter().copied()).collect();
    let peak = |from: f64, to: f64| {
        points
            .iter()
            .filter(|(t, _)| (from..to).contains(t))
            .fold(0.0, |peak: f64, (_, v)| peak.max(*v))
    };
    assert_close(peak(37e-9, 40e-9), peak(1e-9, 4e-9), 1e-2 * peak(1e-9, 4e-9));
    let rises: Vec<f64> = points
        .windows(2)
        .filter(|pair| pair[0].0 > 5e-9 && pair[0].1 < 0.0 && pair[1].1 >= 0.0)
        .map(|pair| pair[0].0 - pair[0].1 * (pair[1].0 - pair[0].0) / (pair[1].1 - pair[0].1))
        .collect();
    let frequency = (rises.len() - 1) as f64 / (rises[rises.len() - 1] - rises[0]);
    let omega = TAU * frequency;
    assert_close(omega * 10e-12 * 50.0 * (omega * 5e-12).tan(), 1.0, 3e-3);
    let longest = table.columns[0].windows(2).map(|pair| pair[1] - pair[0]).fold(0.0, f64::max);
    assert!(longest > 5e-12, "{longest}");
}

/// Every kind of line against the inverse Laplace transform, with errors that
/// shrink with the tolerance.
#[test]
fn waveforms_converge_to_the_telegraph_equations() {
    for (r, l, g, c) in [
        (0.0, 100e-9, 0.0, 40e-12),
        (10.0, 100e-9, 0.0, 40e-12),
        (300.0, 100e-9, 0.0, 40e-12),
        (60.0, 100e-9, 2e-3, 40e-12),
        (10.0, 100e-9, 10e-3, 40e-12),
        (300.0, 0.0, 0.0, 10e-12),
        (300.0, 0.0, 3e-3, 10e-12),
    ] {
        let line = Totals { r, l, g, c };
        // Away from the sharp corners, which the series smears.
        let expected = [1.1e-9, 3.3e-9, 4.7e-9, 7.1e-9, 9.3e-9, 14.9e-9, 19.0e-9].map(|time| {
            let end = |index: usize| {
                let transform = |s: Complex64| {
                    let load = (1.0 / 200.0 + s * 3e-12).inv();
                    pulse(s) * line.ends(s, 30.0, load)[index]
                };
                inverse(transform, time, 20e-9)
            };
            (time, end(0), end(1))
        });
        let errors = [1e-3, 1e-5].map(|reltol| {
            let [r, l, g, c] = [r, l, g, c].map(|total| total / 2.0);
            let table = run(&format!(
                "V1 a 0 pwl(0 0 0.5n 1 8n 1 8.5n 0)
Rs a b 30
O1 b 0 c 0 line
.model line ltra(r={r} l={l} g={g} c={c} len=2)
Rl c 0 200
Cl c 0 3p
.options reltol={reltol} vntol={}
.tran 0.1n 20n",
                reltol * 1e-3
            ));
            let error = |(time, near, far): (f64, f64, f64)| {
                let near = at(&table, "v(b)", time) - near;
                near.abs().max((at(&table, "v(c)", time) - far).abs())
            };
            expected.map(error).into_iter().fold(0.0, f64::max)
        });
        assert!(errors[0] < 1e-3 && errors[1] < 3e-5, "{errors:?} for {line:?}");
    }
}

/// Many echoes, each rounded by a small capacitor. The steps at one end must be
/// short enough for what the other end has sent, also right after a corner,
/// where no earlier point tells how the waveform bends.
#[test]
fn echoes_of_fast_edges_stay_accurate() {
    let line = Totals { r: 0.0, l: 60e-9, g: 0.0, c: 3.6e-12 };
    let (impedance, delay) = ((line.l / line.c).sqrt(), (line.l * line.c).sqrt());
    let table = run(&format!(
        "V1 a 0 pwl(0 0 0.5n 1 8n 1 8.5n 0)
Rs a b 7
T1 b 0 c 0 z0={impedance} td={delay}
Rl c 0 20k
Cl c 0 0.04p
.options reltol=1e-4
.tran 0.1n 8n"
    ));
    for echo in 5..14 {
        let time = f64::from(echo) * delay + 15e-12;
        let transform = |s: Complex64| {
            let load = (1.0 / 20e3 + s * 0.04e-12).inv();
            pulse(s) * line.ends(s, 7.0, load)[1]
        };
        assert_close(at(&table, "v(c)", time), inverse(transform, time, 8e-9), 2e-3);
    }
}

/// The step response of an open RC line is a sum of decays.
#[test]
fn an_rc_line_answers_a_step_by_diffusion() {
    let sections = "U1 a c 0 line l=1m n=25
.model line urc(k=1.2 rperl=1meg cperl=1n)";
    let distributed = "O1 a 0 c 0 line
.model line ltra(r=1meg c=1n len=1m)";
    for (element, tolerance) in [(distributed, 2e-4), (sections, 2e-3)] {
        // R = 1 kohm and C = 1 pF.
        let table = run(&format!(
            "V1 a 0 pwl(0 0 1f 1)
{element}
Rl c 0 1g
.options reltol=1e-4
.tran 10p 3n"
        ));
        for time in [0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 2.9_f64] {
            let sum: f64 = (0..30)
                .map(|n| {
                    let order = f64::from(2 * n + 1);
                    let sign = if n % 2 == 0 { 1.0 } else { -1.0 };
                    sign / order * (-(order * PI / 2.0).powi(2) * time).exp()
                })
                .sum();
            assert_close(at(&table, "v(c)", time * 1e-9), 1.0 - 4.0 / PI * sum, tolerance);
        }
    }
}

#[test]
fn input_impedance_follows_the_frequency() {
    let line = Totals { r: 10.0, l: 100e-9, g: 1e-3, c: 40e-12 };
    let lossless = Totals { r: 0.0, l: 100e-9, g: 0.0, c: 40e-12 };
    let model = ".model line ltra(r=5 l=50n g=0.5m c=20p len=2)";
    for (element, line) in
        [("T1 b 0 c 0 z0=50 td=2n", lossless), (&format!("O1 b 0 c 0 line\n{model}") as &str, line)]
    {
        for load in [1e-3, 50.0, 1e6] {
            for frequency in [1.0, 1e6, 100e6, 125e6, 333e6, 2.5e9] {
                let table = run(&format!(
                    "I1 0 b 0 ac 1
{element}
Rl c 0 {load}
.ac lin 1 {frequency} {frequency}"
                ));
                let s = Complex64::new(0.0, TAU * frequency);
                let (z0, p) = line.waves(s);
                let echo = (load - z0) / (load + z0) * p * p;
                let expected = z0 * (1.0 + echo) / (1.0 - echo);
                let found = phasor(&table, "v(b)");
                assert!((found / expected - 1.0).norm() < 1e-6, "{found} {expected} {frequency}");
            }
        }
    }
}

/// A quarter of a wave turns an impedance over.
#[test]
fn scattering_parameters_of_a_quarter_wave() {
    let table = run("V1 a 0 0 portnum 1 z0 50
V2 b 0 0 portnum 2 z0 50
T1 a 0 b 0 z0=100 f=1g
.sp lin 1 1g 1g");
    // The input shows 100^2 / 50 = 200 ohms.
    let [reflected, passed] = ["s_1_1", "s_2_1"].map(|name| phasor(&table, name));
    assert!((reflected - 0.6).norm() < 1e-12, "{reflected}");
    assert!((passed - Complex64::new(0.0, -0.8)).norm() < 1e-12, "{passed}");
}

/// Values of ngspice 47, and the formula for a line without reactances.
#[test]
fn operating_points_know_the_losses() {
    let circuit = |model: &str| {
        run(&format!(
            "V1 a 0 1
Rs a b 50
O1 b 0 c 0 line
.model line ltra({model})
Rl c 0 200
.op"
        ))
    };
    let table = circuit("r=1 g=1m len=2");
    for (name, expected, tolerance) in [
        ("v(b)", 0.742_717_2, 1e-7),
        ("v(c)", 0.733_905_0, 1e-7),
        ("i(o1#i1)", 5.145_655e-3, 1e-9),
        ("i(o1#i2)", -3.669_52e-3, 1e-8),
    ] {
        assert_close(column(&table, name)[0], expected, tolerance);
    }
    for model in ["r=1 c=1p len=2", "r=1 l=1n c=1p len=2"] {
        assert_close(column(&circuit(model), "v(c)")[0], 200.0 / 252.0, 1e-9);
    }
    assert_close(column(&circuit("l=1n c=1p len=2"), "v(c)")[0], 0.8, 1e-9);
}

#[test]
fn sweeps_see_a_resistance() {
    let table = run("V1 a 0 0
Rs a b 48
O1 b 0 c 0 line
.model line ltra r=1 l=1n c=1p len=2 nocontrol
Rl c 0 50
.dc V1 0 2 1");
    assert_eq!(table.columns[0], [0.0, 1.0, 2.0]);
    assert_close(at(&table, "v(c)", 2.0), 1.0, 1e-9);
}

/// Copies in parallel act like one line of a lower impedance.
#[test]
fn a_multiplier_puts_lines_in_parallel() {
    let circuit = |element: &str| {
        run(&format!(
            "V1 a 0 pwl(0 0 1n 1)
Rs a b 20
{element}
Rl c 0 100
.tran 0.1n 10n"
        ))
    };
    for (single, double) in [
        ("T1 b 0 c 0 z0=50 td=1n", "T1 b 0 c 0 z0=25 td=1n"),
        (
            "O1 b 0 c 0 o\n.model o ltra(r=8 l=50n c=20p len=1)",
            "O1 b 0 c 0 o\n.model o ltra(r=4 l=25n c=40p len=1)",
        ),
        (
            "U1 b c 0 u l=1 n=4\n.model u urc(rperl=100 cperl=20p)",
            "U1 b c 0 u l=1 n=4\n.model u urc(rperl=50 cperl=40p)",
        ),
    ] {
        let inside = single.replace("b 0 c 0", "x 0 y 0").replace("b c 0", "x y 0");
        let twice = circuit(&format!("X1 b c part m=2\n.subckt part x y\n{inside}\n.ends"));
        let once = circuit(double);
        for time in [1e-9, 2.2e-9, 5e-9] {
            let expected = at(&once, "v(c)", time);
            assert_close(at(&twice, "v(c)", time), expected, 1e-4);
        }
    }
}

/// With `uic` a line starts with the waves of its `ic`. A lossless line then has
/// the values of ngspice 47, and they are easy to check by hand.
#[test]
fn initial_waves_run_from_both_ends() {
    let circuit = |line: &str| {
        run(&format!(
            "Rb b 0 100
Rc c 0 25
{line}
.tran 0.05n 3n uic"
        ))
    };
    let table = circuit("T1 b 0 c 0 z0=50 td=1n ic=2,0.01,3,0.02");
    for (time, near, far) in [
        (0.5e-9, 2.666_667, 0.833_333),
        (1.5e-9, -0.555_556, 0.444_444),
        (2.5e-9, -0.296_296, -0.092_592_6),
    ] {
        assert_close(at(&table, "v(b)", time), near, 1e-6);
        assert_close(at(&table, "v(c)", time), far, 1e-6);
    }
    // Opposite currents, and hardly any loss.
    let model = ".model o ltra(r=1u l=50n c=20p len=1)";
    let table = circuit(&format!("O1 b 0 c 0 o ic=2,0.01,3,-0.01\n{model}"));
    assert_close(at(&table, "v(b)", 0.5e-9), (3.0 - 0.5) / 1.5, 1e-5);
    assert_close(at(&table, "v(c)", 0.5e-9), (2.0 + 0.5) / 3.0, 1e-5);
}

/// Pieces of a line in a row are the whole line, also when each is much shorter
/// than the edge and a stub follows them.
#[test]
fn lines_in_a_row_are_one_line() {
    let circuit = |lines: &str| {
        run(&format!(
            "V1 a 0 pulse(0 1 0.5n 0.3n 0.3n 5n)
Rs a b 20
{lines}
T9 c 0 e 0 z0=70 td=0.4n
Re e 0 1k
Rl c 0 200
Cl c 0 1p
.model whole ltra(r=5 l=50n g=0.2m c=20p len=2)
.model part ltra(r=5 l=50n g=0.2m c=20p len=0.5)
.options reltol=1e-4
.tran 0.05n 20n"
        ))
    };
    let whole = circuit("O1 b 0 c 0 whole");
    let parts = circuit("O1 b 0 x 0 part\nO2 x 0 y 0 part\nO3 y 0 z 0 part\nO4 z 0 c 0 part");
    for time in 1..40 {
        let time = f64::from(time) * 0.5e-9;
        for name in ["v(b)", "v(c)", "v(e)"] {
            assert_close(at(&parts, name, time), at(&whole, name, time), 5e-4);
        }
    }
}

/// A switch makes the voltage jump. Its steps get as short as they may, and
/// again when the jump arrives.
#[test]
fn a_jump_arrives_unharmed() {
    let table = run("V1 a 0 1
R1 a b 100
T1 b 0 c 0 z0=50 td=2n
R2 c 0 1meg
S1 c 0 k 0 sw
Vk k 0 pulse(0 1 5n 0.1n 0.1n 20n 50n)
.model sw sw(vt=0.5 vh=0.1 ron=1 roff=1meg)
.options reltol=1e-5
.tran 5p 20n 0 5p");
    // The switch takes the far end from 1 V to 1/51 V of the arriving wave of
    // 2 V, and the source reflects a third.
    let (before, after) = (0.9998, 0.0196059);
    assert_close(at(&table, "v(c)", 5.1e-9), after, 1e-6);
    assert_close(at(&table, "v(b)", 7e-9), before, 1e-6);
    assert_close(at(&table, "v(b)", 7.1e-9), before + (after - before) * 4.0 / 3.0, 1e-6);
}

/// Nothing resists the current around a loop of lossless lines. Like that of
/// inductors it follows from the flux.
#[test]
fn loops_of_lossless_lines_have_an_operating_point() {
    let parallel = "V1 a 0 1 ac 1
Rs a b 50
T1 b 0 c 0 z0=50 td=1n
T2 b 0 c 0 z0=100 td=2n
Rl c 0 50";
    let table = run(&format!("{parallel}\n.op"));
    assert_close(column(&table, "v(c)")[0], 0.5, 1e-9);
    // 50 nH beside 200 nH.
    assert_close(column(&table, "i(t1#i1)")[0], 8e-3, 1e-8);
    assert_close(column(&table, "i(t2#i1)")[0], 2e-3, 1e-8);
    let table = run(&format!("{parallel}\n.tran 0.1n 10n"));
    assert!(column(&table, "v(c)").iter().all(|value| (value - 0.5).abs() < 1e-9));
    // A short line across a source has no voltage and so no current at rest.
    let table = run("V1 a 0 0 ac 1\nT1 a 0 0 0 z0=50 td=1n\n.ac lin 1 100meg 100meg");
    let expected = Complex64::new(0.0, 1.0 / (50.0 * (TAU * 0.1).tan()));
    assert!((phasor(&table, "i(v1)") - expected).norm() < 1e-9);
    // With a voltage the current would grow for ever.
    assert!(try_run("V1 a 0 1\nT1 a 0 0 0 z0=50 td=1n\n.op").is_err());
}

/// The analyses that linearize a circuit at rest, or start there, have the same answer.
#[test]
fn loops_of_lossless_lines_work_in_all_analyses() {
    let ends = "V1 in 0 1 ac 1 sin(1 1 100meg)\nR1 in a 50\nR2 b 0 50\nR3 c 0 100\n";
    let parallel = "T1 a 0 b 0 z0=50 td=1n\nT2 b 0 a 0 z0=70 td=2n\nT3 b 0 c 0 z0=50 td=1n";
    // Two rings that share a side, beside a line that belongs to none.
    let rings = "T1 a 0 b 0 z0=50 td=1n\nT2 c 0 b 0 z0=70 td=2n\nT3 a 0 c 0 z0=60 td=1n\n\
                 T4 d 0 a 0 z0=40 td=1n\nT5 b 0 d 0 z0=90 td=3n\nT6 d 0 e 0 z0=50 td=1n\nR4 e 0 1k";
    let coupled = "P1 a c 0 b b 0 m\nP2 a c 0 b b 0 m len=2\n\
                   .model m cpl c=100p -10p 120p l=300n 50n 250n length=1 r=0 0 0";
    let model = "A1 %hd(a 0) %hd(b 0) %hd(b 0) %hd(c 0) %vd(a 0) %vd(b 0) %vd(b 0) %vd(c 0) m\n\
                 T1 a 0 c 0 z0=50 td=1n\n.model m cpline(l=0.1 ze=70 zo=40 ere=2 ero=2)";
    for lines in [parallel, rings, coupled, model] {
        let run = |analysis: &str| run(&format!("{ends}{lines}\n{analysis}"));
        let mut loads = vec![50.0, 100.0];
        loads.extend(lines.contains("R4").then_some(1000.0));
        let load = 1.0 / loads.iter().map(|ohms| 1.0 / ohms).sum::<f64>();
        let expected = load / (50.0 + load);
        assert_close(column(&run(".op"), "v(b)")[0], expected, 1e-12);
        assert_close(column(&run(".tf v(b) V1"), "transfer_function")[0], expected, 1e-12);
        // The current of each line is the limit of low frequencies.
        let (rest, slow) = (run(".op"), run(".ac lin 1 1k 1k"));
        let names: Vec<_> =
            ["t1#i1", "t2#i1", "t3#i1", "t4#i1", "t5#i1", "p1#i1_1", "p1#i1_2", "p2#i1_1"]
                .map(|name| format!("i({name})"))
                .into_iter()
                .filter(|name| rest.info.variables.iter().any(|known| known.name == *name))
                .collect();
        assert!(!names.is_empty());
        for name in names {
            assert_close(column(&rest, &name)[0], phasor(&slow, &name).re, 1e-8);
        }
        let sensitivity = run(".sens v(b)");
        let slope = 50.0 / (50.0 + load).powi(2) * (load / 50.0).powi(2);
        assert_close(column(&sensitivity, "r2")[0], slope, 1e-9);
        let periodic = run(".hb 100meg 3");
        let small = phasor(&run(".ac lin 1 100meg 100meg"), "v(b)");
        // The first row is the mean, the second one the wave.
        let found = column(&periodic, "v(b)");
        assert_close(found[0], expected, 1e-9);
        assert_close(found[2].hypot(found[3]), small.norm(), 1e-9);
    }
    // 50 nH beside 140 nH, in the other direction, share 10 mA.
    let table = run(&format!("{ends}{}\n.op", parallel.replace("\nT3 b 0 c 0 z0=50 td=1n", "")));
    assert_close(column(&table, "i(t1#i1)")[0], 10e-3 * 140.0 / 190.0, 1e-12);
    assert_close(column(&table, "i(t2#i1)")[0], -10e-3 * 50.0 / 190.0, 1e-12);
}

/// The lines of a pair without a ground nearby return through a second conductor.
#[test]
fn loops_with_a_return_of_their_own_have_an_answer() {
    let circuit = "V1 in 0 1 ac 1\nR1 in a 50\nR2 b 0 50\nR3 c 0 50\nR4 d 0 50\n\
                   T1 a c b d z0=50 td=1n\nT2 b d a c z0=100 td=1n\n";
    let run = |analysis: &str| run(&format!("{circuit}{analysis}"));
    // 1 V drives 5 mA through the four resistors.
    assert_close(column(&run(".tf v(b) V1"), "transfer_function")[0], 0.25, 1e-12);
    let (rest, slow) = (run(".op"), run(".ac lin 1 1k 1k"));
    for (name, expected) in [("i(t1#i1)", 1e-2 / 3.0), ("i(t2#i1)", -5e-3 / 3.0)] {
        assert_close(column(&rest, name)[0], expected, 1e-12);
        assert_close(phasor(&slow, name).re, expected, 1e-8);
    }
}

/// Inductors and sources are no lines, so their loops stay open. The message helps.
#[test]
fn a_loop_with_other_elements_says_what_helps() {
    let circuit = "V1 in 0 1\nR1 in a 50\nR2 b 0 50\nT1 a 0 b 0 z0=50 td=1n\n.tf v(b) V1\n";
    let error = try_run(&format!("{circuit}L1 a b 1n")).unwrap_err().to_string();
    assert!(error.contains("`t1#i1`") && error.contains("put 1 mohm into the ring"), "{error}");
    let table = run(&format!("{circuit}L1 a c 1n\nR3 c b 1m"));
    assert_close(column(&table, "transfer_function")[0], 0.5, 1e-9);
}

/// A batch of operating points for a GPU has no place for memories.
#[test]
fn batches_on_another_device_refuse_lines() {
    let circuit = |line: &str| {
        let (session, _) = load(&format!("V1 a 0 1\n{line}\nR1 b 0 1k\n.op")).unwrap();
        session.check_solver(&[]).map_err(|error| error.to_string())
    };
    for line in ["T1 a 0 b 0 z0=50 td=1n", "O1 a 0 b 0 o\n.model o ltra(r=1 c=1p len=1)"] {
        assert!(circuit(line).unwrap_err().contains("such as delays and lines"), "{line}");
    }
    assert_eq!(circuit("U1 a b 0 u l=1\n.model u urc(rperl=100 cperl=1p)"), Ok(()));
}

/// Four lines of a quarter of a wave in a ring share the power between two
/// ports, a quarter of a period apart, and leave the last port silent.
#[test]
fn a_branch_line_coupler_splits_the_power() {
    let table = run("V1 a 0 0 portnum 1 z0 50
V2 b 0 0 portnum 2 z0 50
V3 c 0 0 portnum 3 z0 50
V4 d 0 0 portnum 4 z0 50
T1 a 0 b 0 z0=35.35533905932738 f=1g
T2 b 0 c 0 z0=50 f=1g
T3 c 0 d 0 z0=35.35533905932738 f=1g
T4 d 0 a 0 z0=50 f=1g
.sp lin 1 1g 1g");
    let half = std::f64::consts::FRAC_1_SQRT_2;
    for (name, re, im) in
        [("s_1_1", 0.0, 0.0), ("s_2_1", 0.0, -half), ("s_3_1", -half, 0.0), ("s_4_1", 0.0, 0.0)]
    {
        let found = phasor(&table, name);
        assert!((found - Complex64::new(re, im)).norm() < 1e-9, "{name} {found}");
    }
}

/// A line that starts from its operating point has nothing to do.
#[test]
fn rest_stays_rest() {
    for line in [
        "T1 b 0 c 0 z0=50 td=1n",
        "O1 b 0 c 0 o\n.model o ltra(r=30 l=50n c=20p len=1)",
        "O1 b 0 c 0 o\n.model o ltra(r=30 l=50n c=20p g=5m len=1)",
        "O1 b 0 c 0 o\n.model o ltra(r=30 c=20p len=1)",
        "O1 b 0 c 0 o\n.model o ltra(r=30 c=20p g=5m len=1)",
        "O1 b 0 c 0 o\n.model o ltra(r=30 g=5m len=1)",
        "U1 b c 0 o l=1\n.model o urc(rperl=100 cperl=20p)",
    ] {
        let table = run(&format!(
            "V1 a 0 1
Rs a b 50
{line}
Rl c 0 100
.tran 0.1n 20n"
        ));
        for name in ["v(b)", "v(c)"] {
            let values = column(&table, name);
            assert!(values.iter().all(|value| (value - values[0]).abs() < 1e-9), "{line} {name}");
        }
    }
}

/// Everything at one temperature has the noise of the real part of its
/// impedance, so lossy lines must have noise and lossless ones none.
#[test]
fn lines_in_equilibrium_have_thermal_noise() {
    for line in [
        "T1 b 0 c 0 z0=50 td=2n",
        "O1 b 0 c 0 o\n.model o ltra(r=30 l=50n c=20p len=2)",
        "O1 b 0 c 0 o\n.model o ltra(r=30 l=50n c=20p g=1m len=2)",
        "O1 b 0 c 0 o\n.model o ltra(r=300 c=20p len=2)",
        "O1 b 0 c 0 o\n.model o ltra(r=30 g=1m len=2)",
        "X1 b c p m=3\n.subckt p x y\nO1 x 0 y 0 o\n.model o ltra(r=90 l=50n c=20p len=2)\n.ends",
        "U1 b c 0 o l=2\n.model o urc(rperl=300 cperl=20p)",
    ] {
        for frequency in [1.0, 50e6, 330e6] {
            let circuit = |analysis: &str| {
                run(&format!(
                    "I1 0 b 0 ac 1
{line}
Rl c 0 80
{analysis} lin 1 {frequency} {frequency}"
                ))
            };
            let impedance = phasor(&circuit(".ac"), "v(b)").re;
            let noise = circuit(".noise v(b) I1");
            let density = column(&noise, "onoise_spectrum")[0].powi(2);
            assert_close(density / (THERMAL * impedance), 1.0, 1e-6);
        }
    }
}

/// At its own temperature a passive part adds as much noise as it takes power
/// away: `F = (1 - |s22|^2) / |s21|^2`.
#[test]
fn lossy_lines_have_the_noise_figure_of_their_loss() {
    for model in ["r=30 l=50n c=20p len=2", "r=30 l=50n g=1m c=20p len=2", "r=100 c=20p len=2"] {
        let table = run(&format!(
            "V1 a 0 0 portnum 1 z0 50
V2 b 0 0 portnum 2 z0 50
O1 a 0 b 0 o
.model o ltra({model})
.sp lin 1 330meg 330meg 1"
        ));
        let [passed, reflected, figure] = ["s_2_1", "s_2_2", "nf"].map(|name| phasor(&table, name));
        let expected = (1.0 - reflected.norm_sqr()) / passed.norm_sqr();
        assert_close(figure.re, 10.0 * expected.log10(), 1e-9);
    }
}

/// Products of a diode travel along the line at their own frequency.
#[test]
fn distortion_passes_a_line_like_its_sections() {
    let circuit = |line: &str| {
        phasor(
            &run(&format!(
                "V1 a 0 0.6 distof1 0.01
Rs a b 50
{line}
D1 c 0 diode
Rl c 0 1k
.model diode d(is=1e-14 cjo=1p)
.disto lin 1 100meg 100meg"
            )),
            "v(c)",
        )
    };
    let exact = circuit("O1 b 0 c 0 o\n.model o ltra(r=100 c=5p len=2)");
    let sections = circuit("U1 b c 0 u l=2 n=40\n.model u urc(k=1.1 rperl=100 cperl=5p)");
    assert!(exact.norm() > 1e-9 && (exact / sections - 1.0).norm() < 1e-2, "{exact} {sections}");
}

/// An edge from digital parts goes through a line and back into them.
#[test]
fn lines_work_beside_digital_parts() {
    let table = run("V1 in 0 pulse(1 0 1n 0.1n 0.1n 4.9n 10n)
A1 [in] [low] ad
A2 low high inv
A3 [high] [a] dac
.model ad adc_bridge(in_low=0.5 in_high=0.5)
.model inv d_inverter(rise_delay=1n fall_delay=1n)
.model dac dac_bridge(out_high=2 t_rise=0.1n t_fall=0.1n)
Rs a b 50
T1 b 0 c 0 z0=50 td=1.3n
Rl c 0 50
.tran 0.1n 40n");
    let far = column(&table, "v(c)");
    assert_close(far.iter().copied().fold(0.0, f64::max), 1.0, 1e-6);
    for time in [12e-9, 17e-9, 22e-9, 33e-9] {
        assert_close(at(&table, "v(c)", time), at(&table, "v(b)", time - 1.3e-9), 1e-6);
    }
}

#[test]
fn poles_need_a_lumped_line() {
    for line in ["T1 a 0 b 0 z0=50 td=1n", "O1 a 0 b 0 o\n.model o ltra(r=1 l=50n c=20p len=1)"] {
        let message =
            try_run(&format!("{line}\nRl b 0 50\nRa a 0 1k\n.pz a 0 b 0 vol pz")).unwrap_err();
        let name = &line[..2].to_lowercase();
        assert!(message.to_string().contains(&format!("poles and zeros: `{name}`")), "{message}");
    }
    // One section: two resistors with the capacitor between them.
    let table = run("Ra a 0 1g
U1 a b 0 u l=1 n=1
.model u urc(rperl=2k cperl=1p)
Rl b 0 1k
.pz a 0 b 0 vol pol");
    let expected = -(1.0 / 1e3 + 1.0 / 2e3) / 1e-12;
    let found = table.columns.iter().flatten().any(|pole| (pole / expected - 1.0).abs() < 1e-6);
    assert!(found, "{:?}", table.columns);
    // Without reactances a line is a network of resistors.
    let line = "O1 a 0 b 0 o\n.model o ltra(r=1 g=1m len=1)";
    try_run(&format!("{line}\nRa a 0 1k\nC1 b 0 1p\nRl b 0 50\n.pz a 0 b 0 vol pol")).unwrap();
}

/// With `isperl` the capacitors of a `U` are those of diodes.
#[test]
fn a_line_of_junctions_leaks() {
    // Values of ngspice 47.
    let table = run("V1 a 0 0.6
R0 a x 1
U1 x b 0 u l=200u n=3
.model u urc(k=2 rperl=5k cperl=10n isperl=1u rsperl=1meg)
.op");
    assert_close(column(&table, "i(v1)")[0], -2.837_044_7e-3, 1e-8);
}

#[test]
fn mistakes_are_named() {
    for (line, expected) in [
        ("T1 a 0 b 0 td=1n", "this line needs `z0`"),
        ("T1 a 0 b 0 z0=50", "needs its delay `td`, or a frequency `f`"),
        ("T1 a 0 b 0 z0=50 td=0", "`td` is 0"),
        ("T1 a 0 b 0 z0=50 f=1g nl=-1", "`nl` is -1"),
        ("T1 a 0 b 0 z0=50 td=1n len=2", "no parameter `len`"),
        ("T1 a 0 b 0 z0=50 td=1n ic=1,2,3,4,5", "`ic` takes"),
        ("O1 a 0 b 0 o\n.model o ltra(r=1 l=1n len=1)", "a line needs `c`"),
        ("O1 a 0 b 0 o\n.model o ltra(r=1 c=1n)", "`len` is missing"),
        ("O1 a 0 b 0 o\n.model o urc", "ltra"),
        ("O1 a 0 b 0 o ic=1,1,1,1\n.model o ltra(r=1 c=1p len=1)", "must be opposite"),
        ("U1 a b 0 u\n.model u urc", "this line needs `l`"),
        ("U1 a b 0 u l=1 n=1.5\n.model u urc", "`n` is 1.5"),
        ("U1 a b 0 u l=1 n=9999\n.model u urc", "`n` is 9999"),
        ("U1 a b 0 u l=1\n.model u urc(k=1)", "`k` is 1"),
        ("U1 a b 0 u l=1\n.model u urc(rperl=-1)", "`rperl` must"),
        ("U1 a b 0 u l=1\n.model u urc(level=2)", "no parameter `level`"),
    ] {
        let messages = load(&format!("V1 a 0 1\n{line}\nR1 b 0 1k\n.op")).err().unwrap();
        assert!(messages.iter().any(|text| text.contains(expected)), "{line}: {messages:?}");
    }
}

#[test]
fn parameters_without_effect_are_reported() {
    let line = "T1 a 0 b 0 z0=50 td=1n rel=2
O1 a 0 b 0 o
.model o ltra(r=1 c=1p len=1 compactrel=1 truncnr)";
    let (_, messages) = load(&format!("V1 a 0 1\n{line}\nR1 b 0 1k\n.op")).unwrap();
    for name in ["rel", "compactrel", "truncnr"] {
        let found = messages
            .iter()
            .any(|text| text.contains(&format!("`{name}` of")) && text.contains("has no effect"));
        assert!(found, "{name}: {messages:?}");
    }
}

/// The source jumps where the wave comes back, but for rounding. Two corners within the shortest
/// step were once tried for ever.
#[test]
fn corners_that_meet_but_for_rounding_do_not_stop_the_time() {
    let text = "V1 r 0 sin(0 1 500000000.0005)
B1 s 0 v={v(r) > 0 ? 1 : 0}
R1 s a 25
T1 a 0 b 0 z0=50 td=1n
R2 b 0 1meg
.tran 20p 30n";
    let (session, _) = load(text).unwrap();
    let cancel = CancelToken::default();
    let limit = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(30));
        limit.cancel();
    });
    let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    let outcome = points.remove(0).analyses.remove(0);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    assert_eq!(outcome.tables[0].columns[0].last(), Some(&30e-9));
}
