//! Circuits with known steady states, for the tests of every method.
//!
//! A [`Case`] is a netlist in `tests/decks` with its answer. The netlist holds
//! the `.pss` and `.hb` statements that a user would write for it, so a test of
//! a method needs three lines:
//!
//! ```ignore
//! let case = case("rc_filter");
//! let tables = case.run(&case.shooting().unwrap()).unwrap();
//! case.check_table(&tables[1], 1e-3);
//! ```

#![allow(dead_code, unused_imports, reason = "every test file uses a part of this")]
#![allow(unreachable_pub, reason = "a test is a crate of its own")]
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod references;
mod settled;

use std::f64::consts::{PI, TAU};
use std::path::PathBuf;

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimResult};
use ohmic_device::{AnalysisSpec, Circuit, Probe};
use ohmic_results::{MemorySink, Run, Silent, Table};
use ohmic_rf::Product;

pub use settled::{Settled, settle};

/// A circuit with a known steady state.
pub struct Case {
    /// The name of its file, without the extension.
    pub name: &'static str,
    netlist: &'static str,
    /// The true fundamental frequency, or those of two tones.
    pub frequencies: Vec<f64>,
    /// The signals whose answer is known, and that answer.
    pub signals: Vec<(&'static str, Vec<Harmonic>)>,
    /// The error of the answer itself, relative to the largest amplitude of the
    /// signal beside its constant part.
    pub uncertainty: f64,
}

/// The amplitude of one product, as [`ohmic_rf::Grid`] defines it. For an
/// oscillator the fundamental of the first signal is real.
#[derive(Clone, Copy, Debug)]
pub struct Harmonic {
    pub product: Product,
    pub amplitude: Complex64,
}

/// Reads the netlist of a case.
macro_rules! deck {
    ($name:literal) => {
        ($name, include_str!(concat!("../decks/", $name, ".cir")))
    };
}

/// Every circuit.
pub fn cases() -> Vec<Case> {
    vec![
        rc_filter(),
        rlc_filter(),
        square_rc(),
        two_tone_filter(),
        multiplier(),
        van_der_pol(),
        stored(deck!("rectifier"), references::RECTIFIER),
        stored(deck!("clipper"), references::CLIPPER),
        stored(deck!("mos_amplifier"), references::MOS_AMPLIFIER),
        stored(deck!("bipolar_amplifier"), references::BIPOLAR_AMPLIFIER),
        diode_mixer(),
        stored(deck!("lc_oscillator"), references::LC_OSCILLATOR),
        stored(deck!("ring_oscillator"), references::RING_OSCILLATOR),
    ]
}

/// The circuit with this name.
pub fn case(name: &str) -> Case {
    cases().into_iter().find(|case| case.name == name).unwrap_or_else(|| panic!("no case {name}"))
}

impl Case {
    /// Any other circuit, whose steady state nobody knows.
    pub fn unknown(name: &'static str, netlist: String) -> Self {
        let netlist = netlist.leak();
        Self { name, netlist, frequencies: Vec::new(), signals: Vec::new(), uncertainty: 0.0 }
    }

    /// Compiles the netlist, which has to be free of errors and warnings.
    pub fn compile(&self) -> (Circuit, Vec<AnalysisSpec>) {
        self.compile_with("")
    }

    /// The same with further statements.
    pub fn compile_with(&self, statements: &str) -> (Circuit, Vec<AnalysisSpec>) {
        let text = self.netlist.replace(".end\n", &format!("{statements}\n.end\n"));
        let loaded = ohmic_circuit::load(PathBuf::from(self.name), text, &[]);
        assert!(loaded.diagnostics.is_empty(), "{}: {:?}", self.name, loaded.diagnostics);
        let deck = loaded.deck.unwrap();
        (deck.circuit, deck.analyses)
    }

    /// The `.pss` statement, which cases of two tones do not have.
    pub fn shooting(&self) -> Option<AnalysisSpec> {
        self.statement("pss")
    }

    /// The `.hb` statement.
    pub fn balance(&self) -> Option<AnalysisSpec> {
        self.statement("hb")
    }

    fn statement(&self, name: &str) -> Option<AnalysisSpec> {
        self.compile().1.into_iter().find(|spec| spec.name() == name)
    }

    /// Whether the circuit oscillates by itself.
    pub fn is_oscillator(&self) -> bool {
        match self.balance() {
            Some(AnalysisSpec::HarmonicBalance(request)) => request.oscillator.is_some(),
            _ => false,
        }
    }

    /// Runs an analysis of this crate.
    pub fn run(&self, spec: &AnalysisSpec) -> SimResult<Vec<Table>> {
        let (circuit, _) = self.compile();
        let mut sink = MemorySink::default();
        let cancel = CancelToken::default();
        let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
        ohmic_rf::run(&circuit, spec, &mut run)?;
        Ok(sink.into_tables())
    }

    /// Compares a complex table over frequency with the answer: the frequency
    /// of every product, and its amplitude to within `tolerance` of the largest
    /// one of the signal. Products that the table lacks are left out, except
    /// for the first ones.
    #[track_caller]
    pub fn check_table(&self, table: &Table, tolerance: f64) {
        assert!(table.info.complex && table.complete, "{}", self.name);
        let scale = table.scale().unwrap();
        for (signal, expected) in &self.signals {
            let index = table.info.variables.iter().position(|v| v.name == *signal).unwrap();
            let column: &[[f64; 2]] = table.columns[index].as_chunks().0;
            let mut compared = 0;
            let found: Vec<Harmonic> = expected
                .iter()
                .filter_map(|harmonic| {
                    let frequency = self.frequency(harmonic.product);
                    let near = |f: &f64| {
                        (f - frequency).abs() <= tolerance * frequency + 1e-9 * self.frequencies[0]
                    };
                    let [re, im] = column[scale.iter().position(near)?];
                    compared += 1;
                    Some(Harmonic { amplitude: Complex64::new(re, im), ..*harmonic })
                })
                .collect();
            assert!(compared >= 2.min(expected.len()), "{}: {scale:?}", self.name);
            self.check(signal, &found, tolerance);
        }
    }

    /// Compares amplitudes with the answer.
    #[track_caller]
    pub fn check(&self, signal: &str, found: &[Harmonic], tolerance: f64) {
        let (_, expected) = self.signals.iter().find(|(name, _)| *name == signal).unwrap();
        let largest = largest(expected);
        for harmonic in found {
            let Some(expected) = expected.iter().find(|e| e.product == harmonic.product) else {
                continue;
            };
            let error = (harmonic.amplitude - expected.amplitude).norm() / largest;
            assert!(
                error <= tolerance,
                "{}: {signal} at {:?} is {}, not {}: {error:e} of the largest",
                self.name,
                harmonic.product,
                harmonic.amplitude,
                expected.amplitude
            );
        }
    }

    /// The true frequency of a product.
    pub fn frequency(&self, product: Product) -> f64 {
        self.frequencies.iter().zip(product).map(|(f, k)| f * f64::from(k)).sum()
    }
}

/// The largest amplitude besides the constant part.
fn largest(harmonics: &[Harmonic]) -> f64 {
    let moving = harmonics.iter().filter(|harmonic| harmonic.product != [0, 0]);
    moving.map(|harmonic| harmonic.amplitude.norm()).fold(0.0, f64::max)
}

/// The unknown that holds a signal such as `v(out)`.
pub fn unknown(circuit: &Circuit, signal: &str) -> usize {
    let (kind, name) = signal.trim_end_matches(')').split_once('(').unwrap();
    let kind = if kind == "v" {
        ohmic_device::UnknownKind::Voltage
    } else {
        ohmic_device::UnknownKind::Current
    };
    let mut unknowns = circuit.topology.unknowns.iter();
    unknowns.position(|info| info.kind == kind && info.name == name).unwrap()
}

/// The unknown that a probe of one node or branch reads.
pub fn probed(probe: Probe) -> usize {
    match probe {
        Probe::Voltage([node, _]) => node.index(),
        Probe::Current(branch) => branch.index(),
    }
}

/// A case whose answer is a formula, with an amplitude for each product.
fn exact(
    (name, netlist): (&'static str, &'static str),
    frequencies: &[f64],
    signal: &'static str,
    products: &[Product],
    amplitude: impl Fn(Product, f64) -> Complex64,
) -> Case {
    let mut case = Case {
        name,
        netlist,
        frequencies: frequencies.to_vec(),
        signals: Vec::new(),
        uncertainty: 1e-12,
    };
    let harmonic = |&product: &Product| Harmonic {
        product,
        amplitude: amplitude(product, TAU * case.frequency(product)),
    };
    let harmonics = products.iter().map(harmonic).collect();
    case.signals.push((signal, harmonics));
    case
}

/// A case whose answer is that of a long transient analysis with short steps.
fn stored((name, netlist): (&'static str, &'static str), found: references::Stored) -> Case {
    let harmonics = |values: &[(f64, f64)]| {
        let numbered = (0..).zip(values);
        let harmonic =
            |(k, &(re, im))| Harmonic { product: [k, 0], amplitude: Complex64::new(re, im) };
        numbered.map(harmonic).collect()
    };
    Case {
        name,
        netlist,
        frequencies: vec![found.frequency],
        signals: found.signals.iter().map(|&(name, values)| (name, harmonics(values))).collect(),
        uncertainty: found.uncertainty,
    }
}

/// `size sin(w t + degrees)` as an amplitude.
fn sine(size: f64, degrees: f64) -> Complex64 {
    Complex64::from_polar(size, degrees.to_radians() - PI / 2.0)
}

fn real(value: f64) -> Complex64 {
    Complex64::new(value, 0.0)
}

/// The response `1 / (1 + j w tau)`.
fn low_pass(omega: f64, tau: f64) -> Complex64 {
    1.0 / Complex64::new(1.0, omega * tau)
}

const FIRST: [Product; 4] = [[0, 0], [1, 0], [2, 0], [3, 0]];

fn rc_filter() -> Case {
    let source = |product: Product| match product {
        [0, 0] => real(0.5),
        [1, 0] => sine(1.0, 0.0),
        _ => real(0.0),
    };
    exact(deck!("rc_filter"), &[1e3], "v(out)", &FIRST, |product, omega| {
        source(product) * low_pass(omega, 1e-4)
    })
}

fn rlc_filter() -> Case {
    let source = |product: Product| match product {
        [1, 0] => sine(1.0, 0.0),
        [3, 0] => sine(0.2, 30.0),
        _ => real(0.0),
    };
    let (r, l, c) = (30.0, 10e-6, 281.4e-12);
    exact(deck!("rlc_filter"), &[1e6], "v(out)", &FIRST, |product, omega| {
        source(product) / Complex64::new(1.0 - omega * omega * l * c, omega * r * c)
    })
}

/// The series of a trapezoidal pulse: each corner adds the change of the slope
/// there, divided by `-(j w)^2`, to the integral over a period.
fn square_rc() -> Case {
    let (delay, rise, width, fall, period) = (100e-9, 50e-9, 250e-9, 150e-9, 1e-6);
    let corners = [
        (delay, 1.0 / rise),
        (delay + rise, -1.0 / rise),
        (delay + rise + width, -1.0 / fall),
        (delay + rise + width + fall, 1.0 / fall),
    ];
    let products: Vec<Product> = (0..=8).map(|k| [k, 0]).collect();
    exact(deck!("square_rc"), &[1e6], "v(out)", &products, |product, omega| {
        if product == [0, 0] {
            return real((width + (rise + fall) / 2.0) / period);
        }
        let terms = corners.iter().map(|(time, slope)| slope * Complex64::cis(-omega * time));
        let sum: Complex64 = terms.sum();
        -2.0 / period * sum / (omega * omega) * low_pass(omega, 1e-7)
    })
}

fn two_tone_filter() -> Case {
    let products = [[0, 0], [1, 0], [0, 1], [1, 1], [-1, 1], [2, 0]];
    let source = |product: Product| match product {
        [0, 0] => real(0.1),
        [1, 0] => sine(1.0, 0.0),
        [0, 1] => sine(0.5, 0.0),
        _ => real(0.0),
    };
    exact(deck!("two_tone_filter"), &[1e3, 1.4142135e3], "v(out)", &products, |product, omega| {
        source(product) * low_pass(omega, 1e-4)
    })
}

/// `sin a sin b = (cos(b - a) - cos(b + a)) / 2`.
fn multiplier() -> Case {
    let products = [[0, 0], [1, 0], [0, 1], [-1, 1], [1, 1], [2, 1]];
    let current = |product: Product| match product {
        [0, 1] => sine(0.3 * 0.2, 0.0),
        [-1, 1] => real(0.1),
        [1, 1] => real(-0.1),
        _ => real(0.0),
    };
    exact(deck!("multiplier"), &[100e3, 137.21e3], "v(out)", &products, |product, omega| {
        current(product) * low_pass(omega, 1e-6)
    })
}

/// The series of Poincare and Lindstedt in `eps`. The frequency is
/// `1 - eps^2 / 16 + 17 eps^4 / 3072`, and the wave to first order
/// `2 cos t + eps (3/4 sin t - 1/4 sin 3 t)`. Here the frequency is right to
/// 1e-10 and the amplitudes to about `eps^2`; the stored values are finer.
fn van_der_pol() -> Case {
    let mut case = stored(deck!("van_der_pol"), references::VAN_DER_POL);
    let eps: f64 = 0.1;
    case.frequencies = vec![1e6 * (1.0 - eps.powi(2) / 16.0 + 17.0 * eps.powi(4) / 3072.0)];
    case
}

/// The stored harmonics of 1 MHz become products of 10 MHz and 11 MHz.
fn diode_mixer() -> Case {
    let mut case = stored(deck!("diode_mixer"), references::DIODE_MIXER);
    case.frequencies = vec![10e6, 11e6];
    let products = [
        [0, 0],
        [-1, 1],
        [-2, 2],
        [2, -1],
        [1, 0],
        [0, 1],
        [-1, 2],
        [3, -1],
        [2, 0],
        [1, 1],
        [0, 2],
        [3, 0],
        [2, 1],
    ];
    for (_, harmonics) in &mut case.signals {
        let megahertz = |[a, b]: Product| (10 * a + 11 * b) as usize;
        let product = |&product: &Product| Harmonic {
            product,
            amplitude: harmonics[megahertz(product)].amplitude,
        };
        *harmonics = products.iter().map(product).collect();
    }
    case
}
