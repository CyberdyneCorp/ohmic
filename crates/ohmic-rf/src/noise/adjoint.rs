//! How small currents anywhere and at any time of the period reach the output.
//!
//! Around the steady state the circuit is linear, with derivatives that repeat:
//! `d(C y)/dt + G y = i`. Written as `y = u e^(j w t)`, the output at the
//! frequency `w` is the mean of `u` over the period. Its derivative by a current
//! at any time is the solution, with the same period, of the adjoint equations
//!
//! ```text
//! -C^T dp/dt + (G + j w C)^T p = e
//! ```
//!
//! where `e` picks the output. If the circuit does not change with time, `p` does
//! not either and is the transfer of `.noise`, however high the frequency.
//!
//! The equations run backwards, with the formula of two stages and order two that
//! is L-stable (Alexander, SIAM J. Numer. Anal. 14, 1977). The end of the period
//! follows from the start by GMRES (Telichevesky, Kundert and White, DAC 1996).

use std::f64::consts::TAU;

use num_complex::Complex64;
use ohmic_base::{CancelToken, PeriodicFailure, SimResult};
use ohmic_device::Topology;
use ohmic_engine::toolkit::{lacks_digits, solver, solver_error};
use ohmic_linalg::SparseLu;

use super::samples::Samples;
use crate::gmres::{self, Goal};
use crate::shooting::pass::DIAGONAL;

/// The stage at the start of the period.
const START: usize = 1;
/// What GMRES has to reach. Errors of the steps are far larger.
const GOAL: Goal = Goal { relative: 1e-9, absolute: 0.0 };
/// A larger rest than this makes the solution worthless.
const WORST: f64 = 1e-6;
/// Unknowns below this share of the largest one count as that large.
const FLOOR: f64 = 1e-12;
/// Most iterations for the vector that belongs to the phase.
const PHASE_ITERATIONS: usize = 20;
/// The last change of that vector, relative to it.
const PHASE_CHANGE: f64 = 1e-8;
/// How much of a transfer the last digit of a matrix may decide.
const LARGEST_LOSS: f64 = 1e-5;

/// What is observed: a combination of the unknowns, times `e^(-j 2 pi k f0 t)`
/// with `k` in `turns`.
///
/// To observe `f + k f0` one may look at this frequency, or turn the output by `k`
/// and look at `f`. Without turns, a circuit at rest has a transfer that does
/// not change with time. With them, long steps do not shift the resonance of an
/// oscillator, next to which the first way needs very short ones.
#[derive(Clone, Copy)]
pub(super) struct Observed<'a> {
    pub(super) output: &'a [Complex64],
    pub(super) turns: u32,
}

/// Solves the adjoint equations on one set of steps.
pub(super) struct Adjoint {
    solvers: Vec<Box<dyn SparseLu<Complex64>>>,
}

/// The equations at one frequency, ready to run.
struct Backwards<'a> {
    samples: &'a Samples,
    solvers: &'a mut [Box<dyn SparseLu<Complex64>>],
    cancel: &'a CancelToken,
}

impl Adjoint {
    pub(super) fn new(samples: &Samples) -> SimResult<Self> {
        let pattern = samples.matrix.pattern();
        let solvers = samples.stages.iter().map(|_| solver(pattern));
        Ok(Self { solvers: solvers.collect::<SimResult<_>>()? })
    }

    /// The transfer from every unknown to the output at each stage.
    pub(super) fn transfers(
        &mut self,
        samples: &Samples,
        topology: &Topology,
        omega: f64,
        observed: Observed<'_>,
        cancel: &CancelToken,
    ) -> SimResult<Vec<Vec<Complex64>>> {
        self.factor(samples, topology, omega, cancel)?;
        let mut run = Backwards { samples, solvers: &mut self.solvers, cancel };
        let zero = vec![Complex64::ZERO; observed.output.len()];
        let first = run.period(&zero, Some(observed))?;
        let sizes = sizes(&first, topology);
        let mut end = last(first);
        run.close(&mut end, &sizes)?;
        run.period(&end, Some(observed))
    }

    /// The perturbation projection vector of an oscillator at each stage: by how
    /// many seconds a charge added to an equation shifts the phase (Demir, Mehrotra
    /// and Roychowdhury, IEEE Trans. CAS I 47, 2000).
    ///
    /// It solves the equations at frequency zero without an output. Its product
    /// with the rates of the charges is 1 at any time. The second value is how much
    /// this product changes over the period on these steps, as a share.
    pub(super) fn phase(
        &mut self,
        samples: &Samples,
        topology: &Topology,
        cancel: &CancelToken,
    ) -> SimResult<(Vec<Vec<Complex64>>, f64)> {
        self.factor(samples, topology, 0.0, cancel)?;
        let mut run = Backwards { samples, solvers: &mut self.solvers, cancel };
        let flow = &samples.stages[START].flow;
        // Their product with the rates stays as it is over the period, while most
        // of what else is in this guess dies out.
        let guess: Vec<Complex64> = flow.iter().map(|&rate| rate.into()).collect();
        let first = run.period(&guess, None)?;
        let mut sizes = sizes(&first, topology);
        let mut vector = last(first);
        let product = normalise(&mut vector, flow)?;
        // In other units the condition on the product would hide the rest of the
        // equations, and a slow change of the amplitude would pass for the phase.
        sizes.iter_mut().for_each(|size| *size /= product);
        for _ in 0..PHASE_ITERATIONS {
            let (next, drift) = run.fixed(&vector, flow, &sizes)?;
            let change = apart(&next, &vector, &sizes);
            vector = next;
            if change <= PHASE_CHANGE {
                let mut course = run.period(&vector, None)?;
                scale_to_rates(&mut course, samples)?;
                return Ok((course, drift));
            }
        }
        Err(PeriodicFailure::NoiseUndamped.into())
    }

    fn factor(
        &mut self,
        samples: &Samples,
        topology: &Topology,
        omega: f64,
        cancel: &CancelToken,
    ) -> SimResult<()> {
        let mut values = Vec::new();
        let slowest = samples.stages.iter().map(|stage| stage.rate).fold(f64::INFINITY, f64::min);
        let longest = samples.stages.iter().position(|stage| stage.rate == slowest);
        for (at, (solver, stage)) in self.solvers.iter_mut().zip(&samples.stages).enumerate() {
            cancel.check()?;
            let factor = Complex64::new(stage.rate, omega);
            let entries = stage.conductances.iter().zip(&stage.capacitances);
            values.clear();
            values.extend(entries.map(|(g, c)| factor * c + g));
            solver.factor(&values).map_err(|error| solver_error(topology, error))?;
            // The longest step holds nodes the least.
            if longest == Some(at)
                && lacks_digits(solver.as_mut(), &samples.matrix, &values, LARGEST_LOSS)
            {
                return Err(PeriodicFailure::NoiseRounding.into());
            }
        }
        Ok(())
    }
}

impl Backwards<'_> {
    /// Runs from the end of the period to its start. The result has every stage,
    /// in the order of the samples.
    fn period(
        &mut self,
        end: &[Complex64],
        observed: Option<Observed<'_>>,
    ) -> SimResult<Vec<Vec<Complex64>>> {
        let mut course = vec![Vec::new(); self.samples.stages.len()];
        let mut now = end.to_vec();
        for step in (0..self.samples.mesh.len()).rev() {
            self.cancel.check()?;
            let inner = self.stage(2 * step, &now, observed);
            let share = (1.0 - DIAGONAL) / DIAGONAL;
            let base: Vec<Complex64> =
                now.iter().zip(&inner).map(|(now, inner)| now + (inner - now) * share).collect();
            now = self.stage(2 * step + 1, &base, observed);
            course[2 * step] = inner;
            course[2 * step + 1].clone_from(&now);
        }
        Ok(course)
    }

    /// Solves `(G + (rate + j w) C)^T p = rate C^T base + e`.
    fn stage(
        &mut self,
        index: usize,
        base: &[Complex64],
        observed: Option<Observed<'_>>,
    ) -> Vec<Complex64> {
        let stage = &self.samples.stages[index];
        let mut values = charge_product(self.samples, index, base);
        values.iter_mut().for_each(|value| *value *= stage.rate);
        if let Some(Observed { output, turns }) = observed {
            let turn = Complex64::cis(-TAU * (f64::from(turns) * stage.turn).fract());
            values.iter_mut().zip(output).for_each(|(value, output)| *value += output * turn);
        }
        self.solvers[index].solve_transpose(&mut values);
        values
    }

    /// Turns `rest`, what a period adds to nothing, into the end of the period
    /// that comes back at its start.
    fn close(&mut self, rest: &mut [Complex64], sizes: &[f64]) -> SimResult<()> {
        let apply = |run: &mut Self, vector: &[Complex64]| -> SimResult<Vec<Complex64>> {
            let after = last(run.period(vector, None)?);
            Ok(vector.iter().zip(after).map(|(before, after)| before - after).collect())
        };
        self.solve(rest, sizes, apply)
    }

    /// One step of Newton's method for the vector that a period leaves as it is
    /// but for a factor near 1, with the product with `flow` equal to 1. Also
    /// returns how far this factor is from 1.
    fn fixed(
        &mut self,
        near: &[Complex64],
        flow: &[f64],
        sizes: &[f64],
    ) -> SimResult<(Vec<Complex64>, f64)> {
        let apply = |run: &mut Self, vector: &[Complex64]| -> SimResult<Vec<Complex64>> {
            let (inner, excess) = vector.split_at(near.len());
            let after = last(run.period(inner, None)?);
            let rows = inner.iter().zip(after).zip(near);
            let mut product: Vec<Complex64> =
                rows.map(|((before, after), near)| before - after + near * excess[0]).collect();
            product.push(along(inner, flow));
            Ok(product)
        };
        let mut vector = vec![Complex64::ZERO; near.len()];
        vector.push(Complex64::ONE);
        let sizes: Vec<f64> = sizes.iter().copied().chain([1.0]).collect();
        self.solve(&mut vector, &sizes, apply)?;
        let excess = vector.pop().map_or(0.0, |excess| excess.norm());
        Ok((vector, excess))
    }

    /// Solves equations known by their product with a vector, by GMRES in the
    /// units of `sizes`.
    fn solve(
        &mut self,
        vector: &mut [Complex64],
        sizes: &[f64],
        apply: impl Fn(&mut Self, &[Complex64]) -> SimResult<Vec<Complex64>>,
    ) -> SimResult<()> {
        let mut failure = None;
        let weights: Vec<f64> = sizes.iter().flat_map(|size| [*size; 2]).collect();
        let mut parts = to_parts(vector);
        let cancel = self.cancel;
        let product = |parts: &[f64]| {
            let result = apply(self, &from_parts(parts));
            result.map_or_else(
                |error| {
                    failure.get_or_insert(error);
                    vec![0.0; parts.len()]
                },
                |product| to_parts(&product),
            )
        };
        let reached = gmres::solve(product, &mut parts, &weights, GOAL, cancel);
        if let Some(error) = failure {
            return Err(error);
        }
        let remaining = reached?.remaining;
        if remaining.is_nan() || remaining > WORST {
            return Err(PeriodicFailure::NoiseUndamped.into());
        }
        vector.copy_from_slice(&from_parts(&parts));
        Ok(())
    }
}

/// `C^T values` at a stage.
pub(super) fn charge_product(
    samples: &Samples,
    stage: usize,
    values: &[Complex64],
) -> Vec<Complex64> {
    let pattern = samples.matrix.pattern();
    let capacitances = &samples.stages[stage].capacitances;
    let column = |places: &[usize]| {
        let places = places[0]..places[1];
        places.map(|place| values[pattern.rows[place] as usize] * capacitances[place]).sum()
    };
    pattern.column_starts.windows(2).map(column).collect()
}

/// The start of the period.
fn last(mut course: Vec<Vec<Complex64>>) -> Vec<Complex64> {
    course.swap_remove(START)
}

/// The largest size of every unknown over the period.
///
/// A transfer belongs to an equation. What is little beside others shows in the unit of
/// this equation: one in units of 1e-15 has transfers that are 1e15 times larger.
fn sizes(course: &[Vec<Complex64>], topology: &Topology) -> Vec<f64> {
    let count = course.first().map_or(0, Vec::len);
    let size = |at: usize| course.iter().map(|values| values[at].norm()).fold(0.0, f64::max);
    let unit = |at: usize| topology.unknowns[at + 1].size.equation;
    let sizes: Vec<f64> = (0..count).map(|at| size(at) * unit(at)).collect();
    let largest = sizes.iter().copied().fold(f64::MIN_POSITIVE, f64::max);
    let sizes = sizes.into_iter().enumerate();
    sizes.map(|(at, size)| size.max(FLOOR * largest) / unit(at)).collect()
}

/// How much the product of the phase vector with the rates of the charges, which
/// is 1 at any time, changes in each step. Other errors of the vector die out.
pub(super) fn phase_errors(samples: &Samples, course: &[Vec<Complex64>]) -> Vec<f64> {
    let steps = samples.mesh.len();
    let starts = course.iter().zip(&samples.stages).skip(START).step_by(2);
    let products: Vec<Complex64> =
        starts.map(|(values, stage)| along(values, &stage.flow)).collect();
    (0..steps).map(|step| (products[(step + 1) % steps] - products[step]).norm()).collect()
}

/// The product with the rates of the charges.
fn along(vector: &[Complex64], flow: &[f64]) -> Complex64 {
    vector.iter().zip(flow).map(|(value, flow)| value * flow).sum()
}

/// Makes the product with the rates of the charges 1. Returns what it was.
fn normalise(vector: &mut [Complex64], flow: &[f64]) -> SimResult<f64> {
    let product = along(vector, flow);
    if !(product.norm() > 0.0 && product.is_finite()) {
        return Err(PeriodicFailure::NoiseUndamped.into());
    }
    vector.iter_mut().for_each(|value| *value /= product);
    Ok(product.norm())
}

/// Makes the mean product with the rates of the charges 1. The errors of the
/// steps let it drift a little along the period.
fn scale_to_rates(course: &mut [Vec<Complex64>], samples: &Samples) -> SimResult<()> {
    let products = course.iter().zip(&samples.stages);
    let mean: Complex64 =
        products.map(|(values, stage)| along(values, &stage.flow) * stage.weight).sum();
    if !(mean.norm() > 0.0 && mean.is_finite()) {
        return Err(PeriodicFailure::NoiseUndamped.into());
    }
    course.iter_mut().flatten().for_each(|value| *value /= mean);
    Ok(())
}

/// The largest difference of two vectors in units of their sizes, relative to
/// the largest entry in these units.
fn apart(a: &[Complex64], b: &[Complex64], sizes: &[f64]) -> f64 {
    let largest = |values: &mut dyn Iterator<Item = f64>| values.fold(0.0, f64::max);
    let change =
        largest(&mut a.iter().zip(b).zip(sizes).map(|((a, b), size)| (a - b).norm() / size));
    change / largest(&mut a.iter().zip(sizes).map(|(a, size)| a.norm() / size))
}

fn to_parts(values: &[Complex64]) -> Vec<f64> {
    values.iter().flat_map(|value| [value.re, value.im]).collect()
}

fn from_parts(parts: &[f64]) -> Vec<Complex64> {
    parts.as_chunks::<2>().0.iter().map(|&[re, im]| Complex64::new(re, im)).collect()
}
