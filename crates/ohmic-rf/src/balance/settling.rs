//! First guesses from a transient analysis with even steps.

use std::f64::consts::FRAC_1_SQRT_2;

use ohmic_base::{CancelToken, SimResult};
use ohmic_device::Circuit;
use ohmic_engine::toolkit::{Evaluator, Point, Stage, StageSolver, Surroundings, is_recoverable};

/// The smallest part of a step that is tried.
const SMALLEST_SHARE: f64 = 1e-6;

/// Follows a circuit in time from any point, with the L-stable formula of two
/// stages and order two (Alexander, SIAM J. Numer. Anal. 14, 1977).
pub(super) struct Settling<'a> {
    solver: StageSolver<'a>,
    pub(super) point: Point,
    charges: Vec<f64>,
    pub(super) time: f64,
}

impl<'a> Settling<'a> {
    /// Starts at `time` with the charges that belong to `point`, which need not
    /// satisfy the equations.
    pub(super) fn new(circuit: &'a Circuit, mut point: Point, time: f64) -> SimResult<Self> {
        let mut evaluator = Evaluator::new(&circuit.topology);
        // Limited devices reach the point after a few evaluations.
        for _ in 0..circuit.options.itl1.max(1) {
            evaluator.begin(&point.state);
            let around = Surroundings::new(circuit, time);
            evaluator.add(&circuit.batches, &around, (&point.x, &point.state), false);
            evaluator.check_finite(&circuit.topology)?;
            point.state.copy_from_slice(evaluator.next_state());
            if !evaluator.is_limited() {
                break;
            }
        }
        let charges = evaluator.charges().to_vec();
        Ok(Self { solver: StageSolver::new(circuit)?, point, charges, time })
    }

    /// Advances to `end`, in smaller steps if Newton's method asks for them.
    pub(super) fn step(&mut self, end: f64, cancel: &CancelToken) -> SimResult<()> {
        let smallest = SMALLEST_SHARE * (end - self.time);
        let mut step = end - self.time;
        while self.time < end {
            let next = if self.time + 1.5 * step > end { end } else { self.time + step };
            match self.advance(next, cancel) {
                Err(error) if is_recoverable(&error) && step > smallest => step *= 0.25,
                result => result?,
            }
        }
        Ok(())
    }

    /// One step. After an error nothing has changed.
    fn advance(&mut self, end: f64, cancel: &CancelToken) -> SimResult<()> {
        let mut point = self.point.clone();
        let gamma = 1.0 - FRAC_1_SQRT_2;
        let step = end - self.time;
        let rate = 1.0 / (gamma * step);
        let history: Vec<f64> = self.charges.iter().map(|q| -rate * q).collect();
        let stage = Stage { time: self.time + gamma * step, rate, history: &history };
        self.solver.solve(&stage, &mut point, cancel)?;
        let share = (1.0 - gamma) / gamma;
        let charges = self.solver.charges().iter().zip(&self.charges);
        let history: Vec<f64> =
            charges.map(|(&now, &before)| -share * rate * (now - before) - rate * before).collect();
        let stage = Stage { time: end, rate, history: &history };
        self.solver.solve(&stage, &mut point, cancel)?;
        self.charges.copy_from_slice(self.solver.charges());
        (self.point, self.time) = (point, end);
        Ok(())
    }
}
