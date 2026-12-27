//! Lines whose losses grow with the frequency, compared with closed forms and
//! with inverse Laplace transforms of the law. `coupled_lines.rs` does the same
//! for several conductors.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::f64::consts::{PI, TAU};

use num_complex::Complex64;
use ohmic_base::CancelToken;
use ohmic_results::{Table, interpolate};
use ohmic_session::{BatchSettings, Session};

const INDUCTANCE: f64 = 250e-9;
const CAPACITANCE: f64 = 100e-12;
const DELAY: f64 = 5e-9;

fn run(text: &str) -> Table {
    let text = format!("lines\n{text}\n.end\n");
    let (session, loaded) = Session::parse("deck.cir".into(), text, &[]);
    let session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    let mut outcome = points.remove(0).analyses.remove(0);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    outcome.tables.remove(0)
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let found = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[found.unwrap_or_else(|| panic!("no `{name}`: {:?}", table.info.variables))]
}

fn at(table: &Table, name: &str, x: f64) -> f64 {
    interpolate(&table.columns[0], column(table, name), x).unwrap()
}

/// A line of 50 ohm and 5 ns.
#[derive(Clone, Copy, Debug)]
struct Line {
    resistance: f64,
    skin: f64,
    tangent: f64,
    cutoff: f64,
}

/// `gd f / sqrt(1 + (f / cutoff)^2)` with the capacitance that belongs to it, as a
/// multiple of `gd cutoff`, for `z = s / (2 pi cutoff)`.
fn relaxations(z: Complex64) -> Complex64 {
    let root = (1.0 - z * z).sqrt();
    2.0 / PI * z * ((1.0 + root) / z).ln() / root
}

impl Line {
    fn leak(&self) -> f64 {
        TAU * CAPACITANCE * self.tangent
    }

    fn card(&self) -> String {
        let Self { resistance, skin, cutoff, .. } = self;
        format!(
            ".model m txl r={resistance} l={INDUCTANCE} c={CAPACITANCE} rs={skin} gd={} \
             fgd={cutoff} length=1",
            self.leak()
        )
    }

    /// Impedance and admittance.
    fn law(&self, s: Complex64) -> [Complex64; 2] {
        let gigahertz = Complex64::new(0.0, 1e9 / self.cutoff);
        let nominal = relaxations(gigahertz).im / (TAU * 1e9);
        let dielectric = relaxations(s / (TAU * self.cutoff)) - nominal * s;
        [
            self.resistance + s * INDUCTANCE + self.skin * (s / PI).sqrt(),
            s * CAPACITANCE + self.leak() * self.cutoff * dielectric,
        ]
    }

    /// The voltages at both ends of the circuit of [`ends`].
    fn ends(&self, s: Complex64) -> [Complex64; 2] {
        let [z, y] = self.law(s);
        let (wave, own) = ((-(z.sqrt() * y.sqrt())).exp(), z.sqrt() / y.sqrt());
        let [near, far] = [30.0, 200.0].map(|end| (end - own) / (end + own));
        let sent = own / (own + 30.0) / (1.0 - near * far * wave * wave);
        [sent * (1.0 + far * wave * wave), sent * wave * (1.0 + far)]
    }
}

/// `line` from `a` to `b` with echoes at both ends.
fn ends(line: &Line, source: &str) -> String {
    format!("V1 s 0 {source}\nR1 s a 30\nY1 a 0 b 0 m\nR2 b 0 200\n{}\n", line.card())
}

const LINES: [Line; 5] = [
    Line { resistance: 0.0, skin: 1e-4, tangent: 0.0, cutoff: 1e13 },
    Line { resistance: 2.0, skin: 1e-2, tangent: 0.0, cutoff: 1e13 },
    Line { resistance: 0.0, skin: 0.0, tangent: 0.02, cutoff: 1e13 },
    Line { resistance: 3.0, skin: 3e-4, tangent: 0.02, cutoff: 2e11 },
    Line { resistance: 0.0, skin: 0.0, tangent: 0.02, cutoff: 5e9 },
];

/// An edge with its echoes is the inverse Laplace transform of the law.
#[test]
fn waveforms_follow_the_law() {
    let (edge, period) = (1e-9, 60e-9);
    for line in LINES {
        let transforms: Vec<_> = (0..4000)
            .map(|k| {
                let s = Complex64::new(9.0, f64::from(k) * PI) / period;
                let source = (1.0 - (-edge * s).exp()) / (edge * s * s);
                (s, line.ends(s).map(|end| end * source))
            })
            .collect();
        for (reltol, limit) in [(1e-3, 7e-4), (1e-4, 1.5e-4)] {
            let table = run(&format!(
                "{}.options reltol={reltol} vntol={}\n.tran 0.1n 29n 0 0.1n",
                ends(&line, "pwl(0 0 1n 1)"),
                1e-3 * reltol
            ));
            for time in (1..58).map(|k| f64::from(k) * 0.5e-9 + 0.03e-9) {
                for (end, name) in ["v(a)", "v(b)"].into_iter().enumerate() {
                    let terms = transforms.iter().enumerate().map(|(k, (s, values))| {
                        let share = if k == 0 { 0.5 } else { 1.0 };
                        share * (values[end] * Complex64::cis(s.im * time)).re
                    });
                    let expected = (9.0 * time / period).exp() / period * terms.sum::<f64>();
                    let error = (at(&table, name, time) - expected).abs();
                    assert!(error < limit, "{name} at {time:e}: {error:e}, {line:?} {reltol}");
                }
            }
        }
    }
}

/// A step on a long matched line with a small skin effect becomes
/// `erfc(a / (2 sqrt(t)))` after the delay, with `a = rs length / (2 Z0 sqrt(pi))`.
#[test]
fn a_step_becomes_an_error_function() {
    let (skin, length) = (2e-4, 20.0);
    let line = Line { resistance: 0.0, skin, tangent: 0.0, cutoff: 1e13 };
    let table = run(&format!(
        "V1 s 0 pwl(0 0 1f 1)\nR1 s a 50\nY1 a 0 b 0 m len={length}\nR2 b 0 50\n{}
.options reltol=1e-5\n.tran 0.1n 115n 0 0.05n",
        line.card()
    ));
    let a = skin * length / (2.0 * 50.0 * PI.sqrt());
    // Values of `erfc(1 / (2 sqrt(x)))`.
    for (x, value) in [(0.25, 0.157_299_207), (1.0, 0.479_500_122), (25.0, 0.887_537_084)] {
        let time = length.mul_add(DELAY, x * a * a);
        let found = 2.0 * at(&table, "v(b)", time);
        // The impedance of the line is not quite 50 ohm, which this neglects.
        assert!((found - value).abs() < 3e-3, "{x}: {found} instead of {value}");
    }
    assert!(at(&table, "v(b)", length * DELAY).abs() < 1e-6);
}

/// The real parts are those of the manuals, and lasting signals see neither.
#[test]
fn small_signals_follow_the_law() {
    for line in LINES {
        for frequency in [1e3, 1e8, 1e9, 2e10] {
            let table = run(&format!("{}.ac lin 1 {frequency} {frequency}", ends(&line, "ac 1")));
            let s = Complex64::new(0.0, TAU * frequency);
            let [z, y] = line.law(s);
            let resistance = line.skin.mul_add(frequency.sqrt(), line.resistance);
            assert!((z.re / resistance - 1.0).abs() < 1e-12 || resistance == 0.0);
            let conductance =
                line.leak() * frequency / (1.0 + (frequency / line.cutoff).powi(2)).sqrt();
            assert!((y.re - conductance).abs() <= 1e-9 * y.norm(), "{y} {conductance}");
            for (name, expected) in ["v(a)", "v(b)"].into_iter().zip(line.ends(s)) {
                let values = column(&table, name);
                let found = Complex64::new(values[0], values[1]);
                assert!((found - expected).norm() < 1e-9, "{found} {expected} {frequency}");
            }
        }
        let table = run(&format!("{}.op", ends(&line, "1")));
        let expected = 200.0 / (230.0 + line.resistance);
        assert!((column(&table, "v(b)")[0] - expected).abs() < 1e-9);
    }
}

/// Steps longer than the delay do not damp a resonance: a short piece of line
/// with 10 pF rings at 3.2 GHz as with small steps.
#[test]
fn long_steps_keep_a_resonance() {
    let largest = |step: &str| {
        let table = run(&format!(
            "I1 0 b exp(0 10m 0 .05n .2n .05n)\nC1 b 0 10p\nY1 b 0 0 0 m
.model m txl l=250p c=0.1p rs=1u length=1\n.tran 100p 20n 0 {step}"
        ));
        let rows = table.columns[0].iter().zip(column(&table, "v(b)"));
        rows.filter(|(time, _)| **time > 18e-9).map(|(_, v)| v.abs()).fold(0.0, f64::max)
    };
    let (free, small) = (largest("100p"), largest("2p"));
    assert!(small > 7e-3 && (free / small - 1.0).abs() < 0.03, "{free} {small}");
}
