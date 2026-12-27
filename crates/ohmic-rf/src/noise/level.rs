//! Time steps that are fine enough for the noise.
//!
//! The steady state is followed on two sets of steps, the finer one with half the
//! length. The noise that both give may differ by the tolerance; until then the
//! steps that seem to cause it are divided.

use std::collections::HashMap;

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimError, SimResult};
use ohmic_device::PeriodicNoiseRequest;

use super::adjoint::{Adjoint, Observed, phase_errors};
use super::density::{Density, Folding, density, gain, largest_gain};
use super::samples::Samples;
use crate::shooting::mesh::Mesh;
use crate::shooting::{Cycle, Resolved};

/// How often the steps are divided for one frequency.
const REFINEMENTS: usize = 10;
/// A refinement that lowers the error by less than this factor is a slow one.
const LEAST_PROGRESS: f64 = 1.5;
/// How much the phase vector may change in a period however short the steps are.
const LOST: f64 = 0.01;

/// What does not depend on the steps.
pub(super) struct Task<'a> {
    pub(super) request: &'a PeriodicNoiseRequest,
    /// One for the output node and minus one for its reference, without ground.
    pub(super) output: Vec<Complex64>,
    /// The equations that the input enters.
    pub(super) input: Option<Vec<(usize, f64)>>,
    pub(super) fundamental: f64,
}

/// The noise at one frequency.
pub(super) struct Response {
    /// White and flicker noise of each generator in the order of [`Levels::names`].
    pub(super) parts: Vec<f64>,
    /// The squared gain from the input, or 0 without one.
    pub(super) gain: f64,
    /// The relative change when the steps were halved.
    pub(super) error: f64,
}

/// How fast noise moves the phase of an oscillator.
pub(super) struct Diffusion {
    /// White and flicker noise of each generator, for each offset.
    pub(super) parts: Vec<Vec<f64>>,
    /// White noise alone, counted on both sides of zero.
    pub(super) white: f64,
    /// The relative change when the steps were halved.
    pub(super) error: f64,
    /// How much the steps change the phase vector over a period, as a share.
    pub(super) drift: f64,
}

/// The circuit on one set of steps.
struct Level {
    samples: Samples,
    adjoint: Adjoint,
}

/// What a level gives for one or more frequencies.
struct Reading {
    densities: Vec<Density>,
    gain: f64,
    largest_gain: f64,
    /// How much the phase vector of an oscillator changes over the period, which
    /// brings it back as it was.
    drift: f64,
}

/// The two sets of steps in use.
pub(super) struct Levels<'a> {
    pub(super) task: Task<'a>,
    cycle: &'a Cycle,
    tolerance: f64,
    cancel: &'a CancelToken,
    /// An unknown that jumps within the period.
    pub(super) jump: Option<String>,
    coarse: Level,
    fine: Level,
    /// The generators seen so far. The number tells those of one name apart.
    generators: Vec<(String, usize)>,
}

impl Level {
    fn new(cycle: &Cycle, mesh: Mesh, cancel: &CancelToken) -> SimResult<Self> {
        let samples = Samples::new(cycle, mesh, cancel)?;
        Ok(Self { adjoint: Adjoint::new(&samples)?, samples })
    }

    /// The noise at the output, which is turned by `turns` harmonics.
    fn response(
        &mut self,
        (cycle, task): (&Cycle, &Task<'_>),
        (folding, turns): (&Folding, u32),
        cancel: &CancelToken,
    ) -> SimResult<Reading> {
        let Self { samples, adjoint } = self;
        let circuit = cycle.circuit();
        let omega = std::f64::consts::TAU * folding.output;
        let observed = Observed { output: &task.output, turns };
        let course = adjoint.transfers(samples, &circuit.topology, omega, observed, cancel)?;
        let found = density(samples, &course, folding, circuit.options.temperature);
        let (gain, largest_gain) = task.input.as_ref().map_or((0.0, 0.0), |input| {
            let harmonic = task.request.input_harmonic - folding.harmonic as i32;
            (gain(samples, &course, input, harmonic), largest_gain(samples, &course, input))
        });
        Ok(Reading { densities: vec![found], gain, largest_gain, drift: 0.0 })
    }

    fn phase(
        &mut self,
        (cycle, task): (&Cycle, &Task<'_>),
        offsets: &[f64],
        cancel: &CancelToken,
    ) -> SimResult<Reading> {
        let Self { samples, adjoint } = self;
        let circuit = cycle.circuit();
        let (course, drift) = adjoint.phase(samples, &circuit.topology, cancel)?;
        let slowest = super::slowest(offsets, [task.fundamental]);
        let errors = phase_errors(samples, &course);
        let at = |&output: &f64| {
            let folding = Folding { output, fundamental: task.fundamental, harmonic: 0, slowest };
            let mut found = density(samples, &course, &folding, circuit.options.temperature);
            // The noise is in proportion to the square of the vector.
            let total = found.total();
            found
                .local
                .iter_mut()
                .zip(&errors)
                .for_each(|(sum, share)| *sum += 2.0 * share * total);
            // The ends of the steady state meet with a gap, as its period is not
            // exact. No division of the steps next to it helps.
            for values in [&mut found.local, &mut found.hidden] {
                if let [first, .., last] = &mut values[..] {
                    (*first, *last) = (0.0, 0.0);
                }
            }
            found
        };
        let densities = offsets.iter().map(at).collect();
        Ok(Reading { densities, gain: 0.0, largest_gain: 0.0, drift })
    }
}

impl<'a> Levels<'a> {
    pub(super) fn new(
        cycle: &'a Cycle,
        task: Task<'a>,
        tolerance: f64,
        cancel: &'a CancelToken,
    ) -> SimResult<Self> {
        let Resolved { mesh, jump } = cycle.resolved(cancel)?;
        let fine = Level::new(cycle, mesh.divided(0.5), cancel)?;
        let coarse = Level::new(cycle, mesh, cancel)?;
        let generators = Vec::new();
        let mut levels = Self { task, cycle, tolerance, cancel, jump, coarse, fine, generators };
        levels.note_generators();
        Ok(levels)
    }

    /// Element and mechanism of every generator.
    pub(super) fn names(&self) -> Vec<String> {
        self.generators.iter().map(|(name, _)| name.clone()).collect()
    }

    /// The noise at the output of a driven circuit.
    pub(super) fn response(&mut self, folding: &Folding) -> SimResult<Response> {
        let (mut fine, error) =
            self.settle(|level, given, cancel| level.response(given, (folding, 0), cancel))?;
        let parts = fine.densities.swap_remove(0).parts;
        Ok(Response { parts: self.arranged(&parts), gain: fine.gain, error })
    }

    /// All noise at the output at an offset from its harmonic, on the present steps.
    pub(super) fn total(&mut self, offset: f64, slowest: f64) -> SimResult<f64> {
        let Task { request, fundamental, .. } = self.task;
        let folding = Folding { output: offset, fundamental, harmonic: 0, slowest };
        let given = (self.cycle, &self.task);
        let reading = self.fine.response(given, (&folding, request.harmonic), self.cancel)?;
        Ok(reading.densities.iter().map(Density::total).sum())
    }

    /// The noise that moves the phase of an oscillator, at each offset.
    pub(super) fn phase(&mut self, offsets: &[f64]) -> SimResult<Diffusion> {
        let (fine, error) =
            self.settle(|level, given, cancel| level.phase(given, offsets, cancel))?;
        let parts: Vec<Vec<f64>> =
            fine.densities.iter().map(|found| self.arranged(&found.parts)).collect();
        let white = parts.first().map_or(0.0, |parts| parts.iter().step_by(2).sum::<f64>());
        Ok(Diffusion { parts, white: 0.5 * white, error, drift: fine.drift })
    }

    /// Divides steps until both levels agree. Returns what the finer one gives,
    /// with the relative difference.
    fn settle(
        &mut self,
        read: impl Fn(&mut Level, (&Cycle, &Task<'_>), &CancelToken) -> SimResult<Reading>,
    ) -> SimResult<(Reading, f64)> {
        let mut refinement = 0;
        let mut last_excess = f64::INFINITY;
        loop {
            let given = (self.cycle, &self.task);
            let coarse = read(&mut self.coarse, given, self.cancel)?;
            let fine = read(&mut self.fine, given, self.cancel)?;
            let (error, excess, mut local) = compare(&coarse, &fine, self.tolerance);
            if excess <= 1.0 {
                return Ok((fine, error));
            }
            if self.jump.is_some() && has_lost_phase(&coarse, &fine) {
                return Err(lost_phase());
            }
            if refinement == REFINEMENTS || !excess.is_finite() {
                return Err(SimError::Request(format!(
                    "`.pnoise`: the noise still changes by {:.1} % when the time steps are \
                     halved; more points may help",
                    100.0 * error
                )));
            }
            refinement += 1;
            // Long steps may also be wrong about how noise reaches the output
            // from steps before them, which no step shows by itself.
            let rest = error - local.iter().sum::<f64>();
            for (step, local) in local.iter_mut().enumerate() {
                *local = local.max(rest * self.coarse.samples.mesh.step(step).width);
            }
            // Where dividing the worst steps was of little use, all are divided.
            let fewest = if excess * LEAST_PROGRESS > last_excess { 2.0 } else { 1.0 };
            last_excess = excess;
            let mesh = self.coarse.samples.mesh.refined(&local, excess, fewest);
            self.fine = Level::new(self.cycle, mesh.divided(0.5), self.cancel)?;
            self.coarse = Level::new(self.cycle, mesh, self.cancel)?;
            self.note_generators();
        }
    }

    /// Adds generators that only show on the present steps.
    fn note_generators(&mut self) {
        for key in numbered(&self.fine.samples) {
            if !self.generators.contains(&key) {
                self.generators.push(key);
            }
        }
    }

    /// Puts the parts of the finer level into the order of `generators`.
    fn arranged(&self, parts: &[f64]) -> Vec<f64> {
        let places: HashMap<_, _> = numbered(&self.fine.samples).into_iter().zip(0..).collect();
        let pair = |key| {
            places.get(key).map_or([0.0; 2], |&at: &usize| [2 * at, 2 * at + 1].map(|at| parts[at]))
        };
        self.generators.iter().flat_map(pair).collect()
    }
}

/// The name of every generator and how many of this name came before.
fn numbered(samples: &Samples) -> Vec<(String, usize)> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    let number = |name| {
        let count: &mut usize = seen.entry(name).or_default();
        *count += 1;
        (name.to_owned(), *count - 1)
    };
    samples.generators.iter().map(|generator| generator.name.as_str()).map(number).collect()
}

/// Whether the phase vector does not come back after a period, and shorter steps
/// change nothing about this. Without a jump that is an accident.
fn has_lost_phase(coarse: &Reading, fine: &Reading) -> bool {
    fine.drift > LOST && (fine.drift - coarse.drift).abs() < LOST * fine.drift
}

fn lost_phase() -> SimError {
    SimError::Request(
        "`.pnoise`: the derivatives of the circuit do not tell how noise shifts the oscillation, \
         because something jumps at a moment that a voltage or current decides, such as an `if` \
         in an expression; give it a steep but smooth slope"
            .to_owned(),
    )
}

/// The largest relative difference of two readings, the same in units of the
/// tolerance with what the steps may hide, and what each step of the coarser one
/// adds.
fn compare(coarse: &Reading, fine: &Reading, tolerance: f64) -> (f64, f64, Vec<f64>) {
    let mut error = 0.0_f64;
    let mut hidden = 0.0_f64;
    let mut local = vec![0.0_f64; coarse.densities[0].local.len()];
    for (coarse, fine) in coarse.densities.iter().zip(&fine.densities) {
        let total = fine.total();
        if total <= 0.0 && coarse.total() <= 0.0 {
            continue;
        }
        error = error.max((total - coarse.total()).abs() / total);
        hidden = hidden.max(fine.hidden.iter().sum::<f64>() / total);
        for (sum, step) in local.iter_mut().zip(&coarse.local) {
            *sum = sum.max(step / total);
        }
    }
    // The noise goes with the square of the phase vector.
    error = error.max(2.0 * fine.drift);
    if fine.largest_gain > 0.0 {
        error = error.max((fine.gain - coarse.gain).abs() / fine.largest_gain);
    }
    (error, error.max(hidden) / tolerance, local)
}
