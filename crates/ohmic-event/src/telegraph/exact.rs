//! The exact equations for small signals of a line that is simulated in
//! sections over time.
//!
//! With the reflections `S` of [`Scattering`] at 1 ohm, opposite voltages and currents of
//! the modes obey `(1 - S) (u1 - u2) = (1 + S) (b1 - b2)`, and equal ones the
//! same with a plus. A passive part whose waves are reflected by `S` sends noise
//! with the correlation `k T (1 - S S^H)` (Bosma, "On the theory of linear noisy
//! systems", 1967). The equations are combined so that their noise does not
//! depend on one another.

use std::f64::consts::TAU;

use num_complex::Complex64;
use ohmic_base::{MatrixSlot, Unknown};
use ohmic_device::Layout;

use super::matrix::Matrix;
use super::modes::{Modes, Totals};
use super::sampled::Sampled;
use super::scatter::Scattering;
use super::wiring::{Probe, Wiring};

type Complex = Matrix<Complex64>;

/// Losses below this share of a wave are rounding.
const NO_LOSS: f64 = 1e-13;

/// What the equations follow from.
#[derive(Clone, Debug)]
pub(super) enum Source {
    /// The totals as the modes see them.
    Law(Totals),
    /// Tables, and the modes.
    Tables(Sampled, Modes),
}

impl Source {
    fn scattering(&self, omega: f64) -> Scattering {
        match self {
            Self::Law(totals) => Scattering::of_line(totals, omega, 1.0),
            Self::Tables(sampled, modes) => {
                let totals = sampled.totals((omega / TAU).abs());
                Scattering::of_line(&totals.seen_by(modes), omega, 1.0)
            }
        }
    }
}

/// See the module.
#[derive(Clone, Debug)]
pub(super) struct Exact {
    source: Source,
    /// The equations of the currents at the first end take opposite waves, and
    /// those at the second end equal ones.
    rows: [Vec<Unknown>; 2],
    /// For each end, the voltages and the currents of all modes there.
    ends: [[Vec<Probe>; 2]; 2],
    /// For each of `rows`, the entries of all unknowns of all probes.
    entries: [Vec<Vec<MatrixSlot>>; 2],
    /// What is left of the equations between sections: each unknown is zero.
    inner: Vec<MatrixSlot>,
}

/// The equations at one frequency: `voltages u = currents b` for each kind of
/// wave, and the densities of their noise for `k T = 1`.
struct Equations {
    voltages: Complex,
    currents: Complex,
    noise: Vec<f64>,
}

impl Exact {
    pub(super) fn new(layout: &mut dyn Layout, source: Source, wiring: &Wiring) -> Self {
        let mut entries = |row: &Unknown| {
            let probes = wiring.ends.iter().flatten().flatten().flat_map(|probe| &probe.0);
            probes.map(|&(column, _)| layout.entry(*row, column)).collect()
        };
        let slots = [0, 1].map(|kind| wiring.currents[kind].iter().map(&mut entries).collect());
        Self {
            source,
            rows: wiring.currents.clone(),
            ends: wiring.ends.clone(),
            entries: slots,
            inner: wiring.inner.iter().map(|&unknown| layout.entry(unknown, unknown)).collect(),
        }
    }

    pub(super) fn slots(&self) -> impl Iterator<Item = MatrixSlot> {
        self.entries.iter().flatten().flatten().chain(&self.inner).copied()
    }

    fn equations(&self, omega: f64) -> [Equations; 2] {
        let Scattering { odd, even } = self.source.scattering(omega);
        [odd, even].map(|reflected| {
            let one = Complex::identity(reflected.size());
            let (combine, noise) = independent(&reflected);
            Equations {
                voltages: combine.times(&one.plus(-1.0, &reflected)),
                currents: combine.times(&one.plus(1.0, &reflected)),
                noise,
            }
        })
    }

    /// The same line at `factor` times its length.
    pub(super) fn stretch(&mut self, factor: f64) {
        match &mut self.source {
            Source::Law(totals) => *totals = totals.scaled(factor),
            Source::Tables(sampled, _) => sampled.stretch(factor),
        }
    }

    /// The equations in place of those of the sections, which put nothing else
    /// into the matrix than `sections`.
    pub(super) fn dispersion(
        &self,
        omega: f64,
        sections: impl Iterator<Item = (MatrixSlot, f64)>,
        out: &mut Vec<(MatrixSlot, Complex64)>,
    ) {
        out.extend(sections.map(|(slot, value)| (slot, Complex64::from(-value))));
        out.extend(self.inner.iter().map(|&slot| (slot, Complex64::ONE)));
        for ((equations, entries), sign) in
            self.equations(omega).iter().zip(&self.entries).zip([-1.0, 1.0])
        {
            for (row, slots) in entries.iter().enumerate() {
                let sides = self.ends.iter().zip([1.0, sign]);
                let numbers = sides.flat_map(|([voltages, currents], sign)| {
                    let voltages = weighted(voltages, equations.voltages.row(row), sign);
                    voltages.chain(weighted(currents, equations.currents.row(row), -sign))
                });
                out.extend(slots.iter().copied().zip(numbers));
            }
        }
    }

    /// The equations with the densities of their noise, for `thermal = 4 k T`.
    pub(super) fn noise(&self, omega: f64, thermal: f64) -> Vec<(Unknown, f64)> {
        let [odd, even] = self.equations(omega);
        let pairs = odd.noise.iter().zip(&even.noise).enumerate();
        // Two ends at once, and `(1 - S) u - (1 + S) b` is twice a wave.
        let density = |share: &f64| 2.0 * thermal * share;
        pairs
            .flat_map(|(k, (odd, even))| {
                [(self.rows[0][k], density(odd)), (self.rows[1][k], density(even))]
            })
            .collect()
    }
}

/// The numbers of all unknowns of `probes`, each with its factor.
fn weighted<'a>(
    probes: &'a [Probe],
    factors: &'a [Complex64],
    sign: f64,
) -> impl Iterator<Item = Complex64> + 'a {
    let probes = probes.iter().zip(factors);
    probes.flat_map(move |(probe, factor)| probe.0.iter().map(move |&(_, w)| factor * (sign * w)))
}

/// A matrix with ones on its diagonal that makes `1 - S S^H` diagonal, and that
/// diagonal, by the elimination of Cholesky.
fn independent(reflected: &Complex) -> (Complex, Vec<f64>) {
    let size = reflected.size();
    let one = Complex::identity(size);
    let conjugate = Complex::new(size, |i, j| reflected.at(j, i).conj());
    let mut losses = one.plus(-1.0, &reflected.times(&conjugate));
    let mut combine = one;
    for step in 0..size {
        let pivot = losses.at(step, step).re;
        if pivot <= NO_LOSS {
            continue;
        }
        let taken = Complex::new(size, |i, j| {
            let factor = if i > step { losses.at(i, step) / pivot } else { Complex64::ZERO };
            if i == j {
                Complex64::ONE
            } else if j == step {
                -factor
            } else {
                Complex64::ZERO
            }
        });
        losses = taken.times(&losses);
        combine = taken.times(&combine);
    }
    let noise = (0..size).map(|k| losses.at(k, k).re.max(0.0)).collect();
    (combine, noise)
}
