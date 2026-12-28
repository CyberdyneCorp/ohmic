//! Coupled transmission lines in whole circuits, compared with the telegraph
//! equations. The reference solves these in another way than the simulator: it
//! raises the chain matrix of a very short piece to a power.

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

fn at(table: &Table, name: &str, x: f64) -> f64 {
    interpolate(&table.columns[0], column(table, name), x).unwrap()
}

/// The only value of a complex signal.
fn phasor(table: &Table, name: &str) -> Complex64 {
    let values = column(table, name);
    Complex64::new(values[0], values[1])
}

#[track_caller]
fn assert_close(actual: f64, expected: f64, tolerance: f64) {
    assert!((actual - expected).abs() <= tolerance, "{actual} differs from {expected}");
}

type Complex = Vec<Vec<Complex64>>;

fn product(a: &Complex, b: &Complex) -> Complex {
    let cell =
        |i: usize, j: usize| a[i].iter().zip(b).map(|(x, row)| x * row[j]).sum::<Complex64>();
    (0..a.len()).map(|i| (0..b[0].len()).map(|j| cell(i, j)).collect()).collect()
}

fn solve(mut a: Complex, mut b: Vec<Complex64>) -> Vec<Complex64> {
    let size = b.len();
    for step in 0..size {
        let pivot =
            (step..size).max_by(|&i, &j| a[i][step].norm().total_cmp(&a[j][step].norm())).unwrap();
        a.swap(step, pivot);
        b.swap(step, pivot);
        for row in (0..size).filter(|&row| row != step) {
            let factor = a[row][step] / a[step][step];
            for k in 0..size {
                let value = factor * a[step][k];
                a[row][k] -= value;
            }
            let value = factor * b[step];
            b[row] -= value;
        }
    }
    (0..size).map(|k| b[k] / a[k][k]).collect()
}

/// `R`, `L`, `G` and `C` of the whole line, each as its upper triangle.
#[derive(Clone)]
struct Lines {
    count: usize,
    r: Vec<f64>,
    l: Vec<f64>,
    g: Vec<f64>,
    c: Vec<f64>,
    /// `rs` and `gd`, if there are any.
    growing: Option<[Vec<f64>; 2]>,
}

/// The cut-off without `fgd`.
const CUTOFF: f64 = 1e13;

/// `gd f` with the capacitance that belongs to it, as a multiple of `gd cutoff`:
/// a sum of relaxations up to the cut-off, for `z = s / (2 pi cutoff)`.
fn relaxations(z: Complex64) -> Complex64 {
    let root = (1.0 - z * z).sqrt();
    2.0 / PI * z * ((1.0 + root) / z).ln() / root
}

impl Lines {
    /// Three different wires with a return of their own resistance.
    fn uneven(resistance: f64, conductance: f64) -> Self {
        let times = |factor: f64, cells: [f64; 6]| cells.map(|cell| factor * cell).to_vec();
        Self {
            count: 3,
            r: times(resistance, [1.2, 0.2, 0.2, 2.2, 0.2, 1.6]),
            l: times(1e-9, [300.0, 80.0, 30.0, 280.0, 90.0, 350.0]),
            g: times(conductance, [1.0, -0.2, 0.0, 1.5, -0.1, 0.8]),
            c: times(1e-12, [110.0, -20.0, -3.0, 130.0, -25.0, 95.0]),
            growing: None,
        }
    }

    /// With losses that grow with the frequency, in shares that differ from those
    /// of the other matrices. The loss tangent is about `tangent`.
    fn growing(self, skin: f64, tangent: f64) -> Self {
        let skin = [1.2, 0.2, 0.2, 2.2, 0.2, 1.6].map(|cell| skin * cell);
        let leak =
            [110.0, -30.0, -1.0, 60.0, -20.0, 150.0].map(|cell| TAU * tangent * 1e-12 * cell);
        Self { growing: Some([skin.to_vec(), leak.to_vec()]), ..self }
    }

    /// Two equal wires.
    fn pair(r: [f64; 2], l: [f64; 2], g: [f64; 2], c: [f64; 2]) -> Self {
        let [r, l, g, c] = [r, l, g, c].map(|[own, mutual]| vec![own, mutual, own]);
        Self { count: 2, r, l, g, c, growing: None }
    }

    fn cell(&self, triangle: &[f64], i: usize, j: usize) -> f64 {
        let (i, j) = (i.min(j), i.max(j));
        triangle[i * self.count - i * (i + 1) / 2 + j]
    }

    /// The model card `name` of a line that is made of `pieces` of this one.
    fn card(&self, name: &str, pieces: f64) -> String {
        let list = |values: &[f64]| {
            values.iter().map(|value| format!("{value:e}")).collect::<Vec<_>>().join(" ")
        };
        let growing = self.growing.as_ref();
        let growing = growing.map(|[rs, gd]| format!("\n+ rs={} gd={}", list(rs), list(gd)));
        format!(
            ".model {name} cpl r={} l={}\n+ g={} c={}\n+ length={}{}",
            list(&self.r),
            list(&self.l),
            list(&self.g),
            list(&self.c),
            1.0 / pieces,
            growing.unwrap_or_default()
        )
    }

    /// What `rs` and `gd` add to an impedance and an admittance. The capacitance
    /// is given at 1 GHz.
    fn growth(&self, s: Complex64, i: usize, j: usize) -> [Complex64; 2] {
        let Some([rs, gd]) = &self.growing else { return [Complex64::ZERO; 2] };
        let nominal = relaxations(Complex64::new(0.0, 1e9 / CUTOFF)).im / (TAU * 1e9);
        let dielectric = CUTOFF * (relaxations(s / (TAU * CUTOFF)) - nominal * s);
        [self.cell(rs, i, j) * (s / PI).sqrt(), self.cell(gd, i, j) * dielectric]
    }

    /// Takes voltages and currents at the first end to those at the second.
    fn chain(&self, s: Complex64) -> Complex {
        const DOUBLINGS: i32 = 14;
        let size = 2 * self.count;
        let short = 0.5_f64.powi(DOUBLINGS);
        let rate = |i: usize, j: usize| match (i < self.count, j < self.count) {
            (true, false) => {
                let j = j - self.count;
                let [growth, _] = self.growth(s, i, j);
                -short * (self.cell(&self.r, i, j) + s * self.cell(&self.l, i, j) + growth)
            }
            (false, true) => {
                let i = i - self.count;
                let [_, growth] = self.growth(s, i, j);
                -short * (self.cell(&self.g, i, j) + s * self.cell(&self.c, i, j) + growth)
            }
            _ => Complex64::ZERO,
        };
        let build = |cell: &dyn Fn(usize, usize) -> Complex64| -> Complex {
            (0..size).map(|i| (0..size).map(|j| cell(i, j)).collect()).collect()
        };
        let one = |i, j| if i == j { Complex64::ONE } else { Complex64::ZERO };
        let rates = build(&rate);
        // Impedances and admittances differ much in size, but not their product.
        let mut chain = build(&one);
        for order in (1..=9).rev() {
            let next = product(&rates, &chain);
            chain = build(&|i, j| one(i, j) + next[i][j] / f64::from(order));
        }
        (0..DOUBLINGS).fold(chain, |chain, _| product(&chain, &chain))
    }

    /// Voltages at both ends with resistors from every conductor to ground, for a
    /// source of 1 V in series with the first one.
    fn ends(&self, s: Complex64, sources: &[f64], loads: &[f64]) -> Vec<Complex64> {
        let count = self.count;
        let chain = self.chain(s);
        // The unknowns are the voltages at the first end. There
        // `i = (e - v) / source`, and at the other end `v = load i`.
        let mut matrix = vec![vec![Complex64::ZERO; count]; count];
        let mut right = vec![Complex64::ZERO; count];
        for k in 0..count {
            for j in 0..count {
                let current = -1.0 / sources[j];
                matrix[k][j] = chain[k][j] + chain[k][count + j] * current
                    - loads[k] * (chain[count + k][j] + chain[count + k][count + j] * current);
            }
            right[k] = -(chain[k][count] - loads[k] * chain[count + k][count]) / sources[0];
        }
        let near = solve(matrix, right);
        let current = |j: usize| {
            (if j == 0 { Complex64::ONE } else { Complex64::ZERO } - near[j]) / sources[j]
        };
        let far = (0..count).map(|k| {
            (0..count).map(|j| chain[k][j] * near[j] + chain[k][count + j] * current(j)).sum()
        });
        let far: Vec<Complex64> = far.collect();
        near.into_iter().chain(far).collect()
    }
}

/// The inverse Laplace transform by its Fourier series, for smooth functions
/// until `longest`.
fn inverse(transforms: &[(Complex64, Vec<Complex64>)], index: usize, time: f64) -> f64 {
    let shift = transforms[0].0.re;
    let period = PI / (transforms[1].0.im - transforms[0].0.im);
    let terms = transforms.iter().enumerate().map(|(k, (s, values))| {
        let share = if k == 0 { 0.5 } else { 1.0 };
        share * (values[index] * Complex64::cis(s.im * time)).re
    });
    (shift * time).exp() / period * terms.sum::<f64>()
}

/// Three conductors with resistors at both ends, a source at the first one and
/// `line` between `a1 a2 a3` and `b1 b2 b3`.
fn three(source: &str, line: &str) -> String {
    format!(
        "V1 s 0 {source}
R1 s a1 50
R2 a2 0 40
R3 a3 0 30
{line}
R4 b1 0 100
R5 b2 0 1k
R6 b3 0 60"
    )
}

const NAMES: [&str; 6] = ["v(a1)", "v(a2)", "v(a3)", "v(b1)", "v(b2)", "v(b3)"];

/// Lines without losses, with own losses, with a common return, and RC lines,
/// with errors that shrink with the tolerance.
#[test]
fn waveforms_converge_to_the_telegraph_equations() {
    let mut diffusive = Lines::uneven(30.0, 0.0);
    diffusive.l = vec![0.0; 6];
    for (lines, limits) in [
        (Lines::uneven(0.0, 0.0), &[(1e-3, 1e-3), (1e-4, 3e-5)][..]),
        (Lines::uneven(1.0, 1e-4), &[(1e-3, 1e-3), (2e-4, 2e-4)]),
        (Lines::uneven(20.0, 0.0), &[(1e-3, 1e-3)]),
        (diffusive, &[(1e-3, 1e-3), (1e-4, 3e-5)]),
        (Lines::uneven(0.0, 0.0).growing(1e-4, 0.0), &[(1e-3, 1e-3)]),
        (Lines::uneven(1.0, 0.0).growing(1e-3, 0.0), &[(1e-3, 3e-4)]),
        (Lines::uneven(3.0, 1e-4).growing(5e-4, 0.02), &[(1e-3, 1e-3)]),
    ] {
        let edge = 1e-9;
        let transforms: Vec<_> = (0..4000)
            .map(|k| {
                let s = Complex64::new(9.0, f64::from(k) * PI) / 60e-9;
                let source = (1.0 - (-edge * s).exp()) / (edge * s * s);
                let ends = lines.ends(s, &[50.0, 40.0, 30.0], &[100.0, 1e3, 60.0]);
                (s, ends.into_iter().map(|value| value * source).collect())
            })
            .collect();
        for &(reltol, limit) in limits {
            let line = format!("P1 a1 a2 a3 0 b1 b2 b3 0 m\n{}", lines.card("m", 1.0));
            let table = run(&format!(
                "{}
.options reltol={reltol} vntol={}
.tran 0.1n 30n",
                three("pwl(0 0 1n 1)", &line),
                reltol * 1e-3
            ));
            for time in [2.2e-9, 5.0e-9, 9.7e-9, 14.3e-9, 21.0e-9, 29.0e-9] {
                for (index, name) in NAMES.into_iter().enumerate() {
                    let expected = inverse(&transforms, index, time);
                    assert_close(at(&table, name, time), expected, limit);
                }
            }
        }
    }
}

#[test]
fn small_signals_follow_the_telegraph_equations() {
    let mut diffusive = Lines::uneven(30.0, 0.0);
    diffusive.l = vec![0.0; 6];
    for lines in [
        Lines::uneven(0.0, 0.0),
        Lines::uneven(3.0, 1e-4),
        Lines::uneven(300.0, 1e-3),
        diffusive,
        Lines::uneven(0.0, 0.0).growing(1e-3, 0.0),
        Lines::uneven(3.0, 1e-4).growing(1e-2, 0.03),
    ] {
        let line = format!("P1 a1 a2 a3 0 b1 b2 b3 0 m\n{}", lines.card("m", 1.0));
        for frequency in [1e3, 1e6, 47e6, 330e6, 2.1e9] {
            let table =
                run(&format!("{}\n.ac lin 1 {frequency} {frequency}", three("ac 1", &line)));
            let s = Complex64::new(0.0, TAU * frequency);
            let expected = lines.ends(s, &[50.0, 40.0, 30.0], &[100.0, 1e3, 60.0]);
            for (name, expected) in NAMES.into_iter().zip(expected) {
                let found = phasor(&table, name);
                assert!((found - expected).norm() < 1e-8, "{found} {expected} {frequency}");
            }
        }
    }
}

/// Equal voltages on two equal wires see one line, and opposite ones another.
#[test]
fn a_pair_has_an_even_and_an_odd_mode() {
    let lines = Lines::pair([8.0, 1.0], [300e-9, 60e-9], [1e-3, -2e-4], [100e-12, -15e-12]);
    for sign in [1.0, -1.0] {
        let model = format!(
            ".model o ltra(r={} l={} g={} c={} len=1)",
            lines.r[0] + sign * lines.r[1],
            lines.l[0] + sign * lines.l[1],
            lines.g[0] + sign * lines.g[1],
            lines.c[0] + sign * lines.c[1]
        );
        let waveform = |sign: f64| format!("pwl(0 0 1n {sign}) dc 0 ac {sign}");
        for analysis in [".tran 0.1n 40n", ".ac dec 5 1k 10g"] {
            let pair = run(&format!(
                "V1 s 0 {}
V2 t 0 {}
R1 s a 20
R2 t b 20
P1 a b 0 c d 0 m
{}
R3 c 0 150
R4 d 0 150
.options reltol=1e-5
{analysis}",
                waveform(1.0),
                waveform(sign),
                lines.card("m", 1.0)
            ));
            let single = run(&format!(
                "V1 s 0 {}
R1 s a 20
O1 a 0 c 0 o
{model}
R3 c 0 150
.options reltol=1e-5
{analysis}",
                waveform(1.0)
            ));
            if analysis.starts_with(".ac") {
                for (ours, theirs) in column(&pair, "v(c)").iter().zip(column(&single, "v(c)")) {
                    assert_close(*ours, *theirs, 1e-10);
                }
                continue;
            }
            for time in (1..40).map(|k| f64::from(k) * 0.97e-9) {
                for name in ["v(a)", "v(c)"] {
                    let expected = at(&single, name, time);
                    assert_close(at(&pair, name, time), expected, 1e-4);
                }
                let expected = sign * at(&pair, "v(c)", time);
                assert_close(at(&pair, "v(d)", time), expected, 1e-9);
            }
        }
    }
}

/// Six ports: all S-parameters at one frequency.
fn scattering(lines: &Lines, frequency: f64) -> Complex {
    let mut text = format!("P1 n1 n2 n3 0 n4 n5 n6 0 m\n{}\n", lines.card("m", 1.0));
    for port in 1..=6 {
        text += &format!("V{port} n{port} 0 0 portnum {port} z0 {}\n", 30 + 10 * port);
    }
    let table = run(&format!("{text}.sp lin 1 {frequency} {frequency}"));
    let cell = |i: usize, j: usize| phasor(&table, &format!("s_{}_{}", i + 1, j + 1));
    (0..6).map(|i| (0..6).map(|j| cell(i, j)).collect()).collect()
}

/// Whatever goes in comes out, or less of it if there are losses, and both
/// directions are alike.
#[test]
fn lines_are_reciprocal_and_passive() {
    let cases = [
        (Lines::uneven(0.0, 0.0), true),
        (Lines::uneven(5.0, 0.0), false),
        (Lines::uneven(200.0, 1e-3), false),
        (Lines::uneven(0.0, 0.0).growing(1e-2, 0.03), false),
    ];
    for (lines, is_lossless) in cases {
        for frequency in [1e5, 60e6, 1.3e9] {
            let s = scattering(&lines, frequency);
            for i in 0..6 {
                for j in 0..i {
                    assert!((s[i][j] - s[j][i]).norm() < 1e-9, "{} {}", s[i][j], s[j][i]);
                }
            }
            // Many mixtures of waves that go in.
            for mixture in 0..40_u32 {
                let wave = |k: usize| {
                    Complex64::cis(f64::from(mixture * mixture) * (k as f64 + 0.3).sqrt())
                        * (1.0 + (f64::from(mixture) * (k + 1) as f64).sin())
                };
                let waves: Vec<Complex64> = (0..6).map(wave).collect();
                let sent: f64 = waves.iter().map(Complex64::norm_sqr).sum();
                let back = s.iter().map(|row| {
                    row.iter().zip(&waves).map(|(s, wave)| s * wave).sum::<Complex64>().norm_sqr()
                });
                let share = back.sum::<f64>() / sent;
                assert!(share < 1.0 + 1e-9, "{share}");
                assert!(!is_lossless || share > 1.0 - 1e-9, "{share}");
            }
        }
    }
}

/// Pieces in a row are the whole, for small signals and over time.
#[test]
fn lines_in_a_row_are_one_line() {
    let lines = Lines::uneven(6.0, 1e-4);
    let whole = format!("P1 a1 a2 a3 0 b1 b2 b3 0 m\n{}", lines.card("m", 1.0));
    let parts = format!(
        "P1 a1 a2 a3 0 c1 c2 c3 0 m len=0.25\nP2 c1 c2 c3 0 b1 b2 b3 0 m len=0.75\n{}",
        lines.card("m", 1.0)
    );
    let run = |line: &str, analysis: &str| {
        run(&format!("{}\n{analysis}", three("pwl(0 0 1n 1) ac 1", line)))
    };
    let [first, second] = [&whole, &parts].map(|line| run(line, ".ac lin 1 210meg 210meg"));
    for name in NAMES {
        assert!((phasor(&first, name) - phasor(&second, name)).norm() < 1e-10);
    }
    let [first, second] = [&whole, &parts].map(|line| run(line, ".tran 0.1n 30n"));
    for time in (1..30).map(|k| f64::from(k) * 1e-9) {
        for name in NAMES {
            assert_close(at(&second, name, time), at(&first, name, time), 2e-3);
        }
    }
}

/// At one temperature the noise at any node is that of the real part of the
/// impedance there.
#[test]
fn lines_in_equilibrium_have_thermal_noise() {
    let pair = Lines::pair([8.0, 1.0], [300e-9, 60e-9], [1e-3, -2e-4], [100e-12, -15e-12]);
    let doubled = "X1 a1 a2 a3 b1 b2 b3 q m=2
.subckt q a1 a2 a3 b1 b2 b3\nP1 a1 a2 a3 0 b1 b2 b3 0 m\n";
    for line in [
        format!("P1 a1 a2 0 b1 b2 0 m\n{}", pair.card("m", 1.0)),
        format!("P1 a1 a2 a3 0 b1 b2 b3 0 m\n{}", Lines::uneven(0.0, 0.0).card("m", 1.0)),
        format!("P1 a1 a2 a3 0 b1 b2 b3 0 m\n{}", Lines::uneven(5.0, 1e-4).card("m", 1.0)),
        format!("P1 a1 a2 a3 0 b1 b2 b3 0 m\n{}", Lines::uneven(300.0, 0.0).card("m", 1.0)),
        format!(
            "P1 a1 a2 a3 0 b1 b2 b3 0 m\n{}",
            Lines::uneven(3.0, 1e-4).growing(1e-3, 0.02).card("m", 1.0)
        ),
        format!("{doubled}{}\n.ends", Lines::uneven(9.0, 1e-4).card("m", 1.0)),
    ] {
        for frequency in [1e3, 50e6, 330e6] {
            let circuit = |analysis: &str| {
                run(&format!(
                    "{}\nI1 0 b2 ac 1\n{analysis} lin 1 {frequency} {frequency}",
                    three("0", &line)
                ))
            };
            let impedance = phasor(&circuit(".ac"), "v(b2)").re;
            let density = column(&circuit(".noise v(b2) I1"), "onoise_spectrum")[0].powi(2);
            assert_close(density / (THERMAL * impedance), 1.0, 1e-6);
        }
    }
}

/// Direct current sees the resistances, and nothing moves from there.
#[test]
fn rest_stays_rest() {
    for lines in [
        Lines::uneven(0.0, 0.0),
        Lines::uneven(5.0, 0.0),
        Lines::uneven(5.0, 3e-3),
        Lines::uneven(300.0, 0.0),
        Lines::uneven(5.0, 3e-3).growing(1e-3, 0.02),
        Lines::uneven(0.0, 0.0).growing(1e-3, 0.02),
    ] {
        let line = format!("P1 a1 a2 a3 0 b1 b2 b3 0 m\n{}", lines.card("m", 1.0));
        let rest = run(&format!("{}\n.op", three("1", &line)));
        let expected =
            lines.ends(Complex64::new(1.0, 0.0), &[50.0, 40.0, 30.0], &[100.0, 1e3, 60.0]);
        for (name, expected) in NAMES.into_iter().zip(expected) {
            assert_close(column(&rest, name)[0], expected.re, 1e-5);
        }
        let table = run(&format!("{}\n.tran 0.1n 20n", three("1", &line)));
        for name in NAMES {
            let values = column(&table, name);
            assert!(values.iter().all(|value| (value - values[0]).abs() < 1e-9), "{name}");
        }
    }
    let line = format!("P1 a1 a2 a3 0 b1 b2 b3 0 m\n{}", Lines::uneven(5.0, 0.0).card("m", 1.0));
    let table = run(&format!("{}\n.dc V1 0 2 1", three("0", &line)));
    let [first, second] = [1.0, 2.0].map(|v| at(&table, "v(b1)", v));
    assert_close(second, 2.0 * first, 1e-12);
}

/// Times, and what ngspice 47 has for `v(a)`, `v(c)` and `v(d)`.
const NGSPICE: [(f64, f64, f64, f64); 4] = [
    (1e-9, 0.425_36, 0.070_33, -0.012_28),
    (2.5e-9, 0.655_00, 0.676_04, -0.025_34),
    (4e-9, 0.667_37, 0.666_15, 0.001_61),
    (11e-9, 0.666_68, 0.666_61, 0.0),
];

/// The approximation of ngspice is off by less than 1 mV here. At rest it has
/// 0.66661 V, but the resistors divide 1 V to 100 / 150.1524 = 0.66599 V.
#[test]
fn a_pair_agrees_with_ngspice() {
    let table = run("V1 s 0 pwl(0 0 1.5n 1)
R1 s a 50
R2 b 0 10
P1 a b 0 c d 0 m len=0.3048
.model m cpl(r=0.5 0 0.5 l=247.3n 31.65n 247.3n g=0 0 0 c=31.4p -2.45p 31.4p length=1)
R3 c 0 100
R4 d 0 100
.tran 0.02n 20n");
    for (time, near, far, quiet) in NGSPICE {
        for (name, expected) in [("v(a)", near), ("v(c)", far), ("v(d)", quiet)] {
            assert_close(at(&table, name, time), expected, 1e-3);
        }
    }
}

/// `Y` is another way to write `O`.
#[test]
fn a_simple_lossy_line_is_a_lossy_line() {
    let circuit = |line: &str, analysis: &str| {
        run(&format!("V1 a 0 pwl(0 0 1n 1) ac 1\nR1 a b 30\n{line}\nR2 c 0 200\n{analysis}"))
    };
    let lossy = "O1 b 0 c 0 o\n.model o ltra(r=5 l=50n g=1m c=20p len=2)";
    let simple = "Y1 b 0 c 0 y len=2\n.model y txl(r=5 l=50n g=1m c=20p length=7)";
    for analysis in [".tran 0.1n 10n", ".ac dec 3 1k 1g", ".op"] {
        let [first, second] = [lossy, simple].map(|line| circuit(line, analysis));
        assert_eq!(first.columns, second.columns);
        assert!(second.info.variables.iter().any(|variable| variable.name == "i(y1#i2)"));
    }
}

/// Copies in parallel share the current.
#[test]
fn a_multiplier_puts_lines_in_parallel() {
    let lines = Lines::uneven(6.0, 1e-4);
    let one = format!("P1 a1 a2 a3 0 b1 b2 b3 0 m\n{}", lines.card("m", 1.0));
    let circuit = |line: &str, factor: f64| {
        let resistors: String = [(50.0, "s", "a1"), (40.0, "a2", "0"), (90.0, "b1", "0")]
            .iter()
            .chain(&[(30.0, "a3", "0"), (60.0, "b2", "0"), (70.0, "b3", "0")])
            .map(|(value, from, to)| format!("R{from}{to} {from} {to} {}\n", value / factor))
            .collect();
        run(&format!("V1 s 0 pwl(0 0 1n 1)\n{resistors}{line}\n.tran 0.1n 20n"))
    };
    let single = circuit(&one, 1.0);
    let twice = format!("X1 a1 a2 a3 b1 b2 b3 q m=2\n.subckt q a1 a2 a3 b1 b2 b3\n{one}\n.ends");
    let double = circuit(&twice, 2.0);
    for time in (1..20).map(|k| f64::from(k) * 1e-9) {
        for name in NAMES {
            assert_close(at(&double, name, time), at(&single, name, time), 1e-6);
        }
    }
}

#[test]
fn mistakes_are_named() {
    let model = "r=1 0 1 l=2n 1n 2n c=1p 0 1p length=1";
    for (line, expected) in [
        ("P1 a b 0 c d m".to_owned(), "needs the conductors and the return node"),
        (
            format!("P1 a b 0 c d 0 m\n.model m cpl({})", model.replace("2n 1n 2n", "2n 1n")),
            "`l` has 2 values, but 2 conductors need 3",
        ),
        (
            format!("P1 a b 0 c d 0 m\n.model m cpl({})", model.replace("length=1", "")),
            "`length` is missing",
        ),
        (format!("P1 a b 0 c d 0 m len=-1\n.model m cpl({model})"), "`len` is -1"),
        (format!("P1 a b 0 c d 0 m ic=1\n.model m cpl({model})"), "no parameter `ic`"),
        (format!("P1 a b 0 c d 0 m\n.model m cpl({model} x=1)"), "no parameter `x`"),
        (
            format!("P1 a b 0 c d 0 m\n.model m cpl({})", model.replace("2n 1n 2n", "2n 3n 2n")),
            "`l` must be positive definite",
        ),
        (
            format!("P1 a b 0 c d 0 m\n.model m cpl({})", model.replace("1p 0 1p", "1p -1p 1p")),
            "`c` must be positive definite",
        ),
        (
            format!("P1 a b 0 c d 0 m\n.model m cpl({})", model.replace("1 0 1", "1 2 1")),
            "`r` must not have a negative eigenvalue",
        ),
        (
            format!("P1 a b 0 c d 0 m\n.model m cpl({})", model.replace("r=1 0 1 l=2n 1n 2n", "")),
            "without `l`, `r` must be",
        ),
        ("P1 a b 0 c d 0 m\n.model m txl(r=1)".to_owned(), "cpl"),
        ("Y1 a 0 c 0 m\n.model m txl(r=1 c=1p)".to_owned(), "`length` is missing"),
    ] {
        let messages = load(&format!("{}\n.op", three("1", &line))).err().unwrap();
        assert!(messages.iter().any(|text| text.contains(expected)), "{line}: {messages:?}");
    }
    let positive =
        format!("P1 a b 0 c d 0 m\n.model m cpl({})", model.replace("1p 0 1p", "1p 0.1p 1p"));
    let (_, messages) = load(&format!("{}\n.op", three("1", &positive))).unwrap();
    assert!(messages.iter().any(|text| text.contains("counts as negative")), "{messages:?}");
    let positive = format!("P1 a b 0 c d 0 m\n.model m cpl({model} g=1m 0.1m 1m)");
    let (_, messages) = load(&format!("{}\n.op", three("1", &positive))).unwrap();
    assert!(messages.iter().any(|text| text.contains("the conductance between")), "{messages:?}");
    let nodes = |end: char| (0..65).map(|k| format!("{end}{k} ")).collect::<String>();
    let wide = format!("P1 {}0 {}0 m\n.model m cpl({model})", nodes('p'), nodes('q'));
    let messages = load(&format!("{}\n.op", three("1", &wide))).err().unwrap();
    assert!(messages.iter().any(|text| text.contains("at most 64 conductors")), "{messages:?}");
}

/// Two conductors with losses far above their impedance. `.ac` is exact, and at
/// a very low frequency it is the operating point.
fn leaky(r: &str, g: &str) -> String {
    format!(
        "V1 in 0 dc 1 ac 1\nR1 in a 2\nR2 b 0 6k\nR3 c 0 3k\nR4 d 0 200\nP1 a b 0 c d 0 m\n\
         .model m cpl r={r} l=300n 60n 250n g={g} c=100p -20p 130p length=1\n"
    )
}

#[test]
fn an_operating_point_is_exact_or_has_a_warning() {
    let mut warned = 0;
    for (r, g) in [
        ("66k 7.9k 58.9k", "4.68 -0.387 5.85"),
        ("14k 1k 9k", "3.9 -0.5 1"),
        ("90 9 300", "4m -1m 7m"),
        ("800k 90k 200k", "0.2 -0.01 3"),
        ("98k 1k 9k", "2.9 -0.5 0.6"),
    ] {
        let circuit = leaky(r, g);
        let (_, messages) = load(&format!("{circuit}.op")).unwrap();
        let rest = run(&format!("{circuit}.op"));
        let slow = run(&format!("{circuit}.ac lin 1 1u 1u"));
        let has_warning = messages.iter().any(|text| text.contains("in `.op`, `.dc` and `.tran`"));
        warned += usize::from(has_warning);
        for name in ["v(a)", "v(b)", "v(c)", "v(d)"] {
            let error = (column(&rest, name)[0] - phasor(&slow, name).re).abs();
            assert!(has_warning || error < 1e-3, "{name} is off by {error} for {r}: {messages:?}");
        }
    }
    assert!((1..5).contains(&warned), "{warned} warnings");
}

/// The unknowns between sections are no part of the circuit, and equal lines
/// need one warning.
#[test]
fn results_do_not_show_the_sections() {
    let circuit =
        leaky("98k 1k 9k", "2.9 -0.5 0.6").replace("\n.model", "\nP2 a b 0 c d 0 m\n.model");
    let (_, messages) = load(&format!("{circuit}.op")).unwrap();
    let about_modes = messages.iter().filter(|text| text.contains("between badly matched ends"));
    assert_eq!(about_modes.count(), 1, "{messages:?}");
    for analysis in [".op", ".ac lin 1 1k 1k", ".dc V1 0 1 1", ".tran 1n 2n"] {
        let table = run(&format!("{circuit}R5 d e 1k\n{analysis}"));
        let names: Vec<&str> =
            table.info.variables.iter().map(|variable| variable.name.as_str()).collect();
        let lines: Vec<&&str> = names.iter().filter(|name| name.contains('#')).collect();
        assert_eq!(lines.len(), 8, "{analysis}: {names:?}");
        assert!(lines.iter().all(|name| name.starts_with("i(p")), "{analysis}: {names:?}");
        assert!(names.contains(&"v(e)"));
    }
}

/// Nothing is connected to one wire of a line between two transistors. Its voltage follows from its
/// charge of zero, `c22 v + c12 u = 0`, however large the currents beside it are.
#[test]
fn an_open_wire_rests_without_charge() {
    let circuit = "Vcc p 0 1.25\nVee n 0 -3\nV1 1 0 -0.4\n\
                   Q1 p 1 e qn\nQ2 8 1 e qn\nRe e n 1k\nRl p 8 455\nP1 e a 0 b c 0 pl\nRb b 0 1k\n\
                   .model pl cpl r=0.2 0 0.2 l=87n 78n 87n c=0.9p -0.6p 0.9p g=0 0 0 length=2\n\
                   .model qn npn bf=150 vaf=20 is=4e-17 rb=300 rc=100\n";
    let table = run(&format!("{circuit}.op\n"));
    let value = |name: &str| column(&table, name)[0];
    let driven = (value("v(e)") + value("v(b)")) / 2.0;
    assert!(driven < -1.0, "{driven}");
    assert_close(value("v(a)"), driven * 0.6 / 0.9, 1e-6);
    assert_close(value("v(c)"), value("v(a)"), 1e-9);
    // A transient analysis starts there and stays.
    let table = run(&format!("{circuit}.tran 0.1n 5n\n"));
    assert!(column(&table, "v(a)").iter().all(|v| (v - driven * 0.6 / 0.9).abs() < 1e-6));
}

/// A current that flows into an open wire has no place to go, so there is no operating point. Beside
/// 100 A it is as small as a rounding error, and must not pass for one.
#[test]
fn a_small_current_into_an_open_wire_is_no_rounding_error() {
    for current in ["1e-13", "1e-15"] {
        let outcome = try_run(&format!(
            "V1 p 0 10\nR1 p 0 0.1\nQ1 p b e qn\nVb b 0 5\nRe e 0 1\n\
             .model qn npn(is=1e-15 rb=1 rc=0.01)\nP1 e a 0 b c 0 pl\n\
             .model pl cpl r=0.2 0 0.2 l=87n 78n 87n c=0.9p -0.6p 0.9p g=0 0 0 length=2\n\
             I1 0 a {current}\n.op"
        ));
        assert!(matches!(outcome, Err(SimError::Singular { .. })), "{current}: {outcome:?}");
    }
}
