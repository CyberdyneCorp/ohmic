//! Time steps along the envelopes.
//!
//! The method is the one of Alexander with two stages (SIAM J. Numer. Anal. 14, 1977). It is of
//! second order, damps what is faster than a step, and never looks at the start of a step, where
//! a signal may jump.

use ohmic_base::SimResult;
use ohmic_engine::toolkit::is_recoverable;
use ohmic_results::{Observer, Progress};

use super::samples::Samples;
use crate::balance::newton::{Balance, State, largest};
use crate::progress::Stage;
use crate::settings::Tolerances;
use crate::signals::{Signal, too_fast};

/// The place of the first stage, `1 - 1 / sqrt(2)`.
const STAGE: f64 = 1.0 - std::f64::consts::FRAC_1_SQRT_2;
/// The error of a step in units of the third derivative times `h^3`: `1/6` less the same term of the method.
const ERROR: f64 = 0.0404;
/// The first step after a corner, as a share of the longest.
const FIRST: f64 = 1.0 / 64.0;
/// How often a corner is left again with smaller steps, and by how much.
const RESTARTS: usize = 6;
const RESTART: f64 = 1.0 / 8.0;
/// The most by which one step is longer than the last one.
const GROWTH: f64 = 2.0;
/// The share of a period of the fastest carrier that no step falls below because of its error.
const SHORTEST: f64 = 1e-3;
/// A step that ends at a corner stays this share of its length before it.
const BEFORE: f64 = 1e-9;

/// The solution at one time, with the charges from which the next step starts.
#[derive(Clone)]
struct Moment {
    time: f64,
    state: State,
    charges: Vec<f64>,
}

/// Where the steps after a corner began, until their errors are known.
struct Corner {
    moment: Moment,
    results: usize,
    step: f64,
    restarts: usize,
}

/// The tolerance of Newton's method in a step as a multiple of that for a steady state. It stays a
/// hundredth of the error that a step may have.
const LOOSER: f64 = 10.0;

/// Follows the envelopes.
pub(super) struct Stepper<'b, 'a> {
    balance: &'b mut Balance<'a>,
    signals: Vec<Signal>,
    periods: Vec<f64>,
    longest: f64,
    /// The times and components of up to three steps before, the last one first. They belong to one
    /// smooth piece.
    past: Vec<(f64, Vec<f64>)>,
    /// The largest component of each unknown so far.
    pub(super) sizes: Vec<f64>,
    pub(super) steps: usize,
    pub(super) samples: Samples,
}

impl<'b, 'a> Stepper<'b, 'a> {
    pub(super) fn new(
        balance: &'b mut Balance<'a>,
        signals: Vec<Signal>,
        periods: Vec<f64>,
        longest: f64,
        samples: Samples,
    ) -> Self {
        let sizes = vec![0.0; balance.linearised.pattern.size];
        Self { balance, signals, periods, longest, past: Vec::new(), sizes, steps: 0, samples }
    }

    /// Goes from the steady state `first` through `count` times. Returns the components at each, and
    /// the last state.
    pub(super) fn follow(
        &mut self,
        first: State,
        count: usize,
        stage: &mut Stage<'_>,
    ) -> SimResult<(Vec<Vec<f64>>, State)> {
        let mut results = vec![first.components.clone()];
        let charges = self.balance.charges(&first)?;
        let mut now = Moment { time: 0.0, state: first, charges };
        self.remember(&now);
        let strict = self.balance.tolerances;
        let looser = &mut self.balance.tolerances;
        for tolerance in [&mut looser.relative, &mut looser.voltage, &mut looser.current] {
            *tolerance *= LOOSER;
        }
        let mut wish = FIRST * self.longest;
        let mut corner = None;
        while results.len() < count {
            let result = results.len() as f64 * self.longest;
            let bend = self.next_corner(now.time).filter(|&bend| bend <= result);
            let end = bend.unwrap_or(result);
            let step = self.smooth_step(now.time, end, wish)?;
            let lands = step >= end - now.time;
            let inside = if lands && bend.is_some() { BEFORE * step } else { 0.0 };
            let next = match self.step(&now, step - inside) {
                Err(error) if is_recoverable(&error) && step > self.shortest() => {
                    wish = step / 4.0;
                    continue;
                }
                next => next?,
            };
            let ratio = self.error(&next);
            if let Some(ratio) = ratio.filter(|&ratio| ratio > 1.0)
                && step > self.shortest()
            {
                let retry = corner.take_if(|corner: &mut Corner| corner.restarts < RESTARTS);
                if let Some(mut before) = retry {
                    // The first steps were too long already.
                    before.step *= RESTART;
                    before.restarts += 1;
                    wish = before.step;
                    now = before.moment.clone();
                    results.truncate(before.results);
                    self.samples.return_to(now.time);
                    self.past.clear();
                    corner = Some(before);
                } else {
                    wish = step * (0.9 * ratio.powf(-1.0 / 3.0)).max(0.2);
                }
                continue;
            }
            if ratio.is_some() {
                corner = None;
            }
            let factor = ratio.map_or(1.0, |ratio| (0.9 * ratio.powf(-1.0 / 3.0)).min(GROWTH));
            // A step that was cut short says little about the next one.
            wish = if lands { wish.max(factor * step) } else { factor * step };
            now = next;
            self.steps += 1;
            self.remember(&now);
            self.samples.add(now.time, &now.state.components);
            if lands {
                now.time = end;
                if end == result {
                    results.push(now.state.components.clone());
                    stage.progress(&Progress::Fraction(results.len() as f64 / count as f64));
                }
            }
            if lands && bend.is_some() {
                self.past.clear();
                wish = FIRST * self.longest;
                let results = results.len();
                corner = Some(Corner { moment: now.clone(), results, step: wish, restarts: 0 });
            }
            if corner.is_none() {
                self.samples.sum_up(&results, false);
            }
        }
        self.samples.sum_up(&results, true);
        self.balance.tolerances = strict;
        self.balance.linearised.harmonics.growth = 0.0;
        self.balance.before.clear();
        Ok((results, now.state))
    }

    fn shortest(&self) -> f64 {
        SHORTEST * self.periods.iter().copied().fold(f64::INFINITY, f64::min)
    }

    fn next_corner(&self, time: f64) -> Option<f64> {
        let least = time + 1e-9 * self.longest;
        let corners = self.signals.iter().filter_map(|signal| signal.next_corner(least));
        corners.min_by(f64::total_cmp)
    }

    /// A step of about `wish` towards `end`, in which all signals are smooth.
    fn smooth_step(&mut self, time: f64, end: f64, wish: f64) -> SimResult<f64> {
        let left = end - time;
        let mut step = match left / wish.min(self.longest) {
            // Rounding must not leave a tiny step.
            share if share <= 1.0 + 1e-6 => left,
            share if share < 2.0 => 0.5 * left,
            _ => wish.min(self.longest),
        };
        // A signal has to be smooth over a period of the carrier, or up to its next corner.
        let period = self.periods.iter().copied().fold(f64::INFINITY, f64::min);
        let ahead = self.next_corner(time).map_or(period, |corner| period.min(corner - time));
        let mut witness = self.balance.circuit.witness();
        for signal in &mut self.signals {
            while step >= ahead && signal.rough(&mut witness, [time, time + step]).is_some() {
                step *= 0.5;
            }
            // Looked at over many periods alone, a carrier can seem to stand still.
            if let Some(row) = signal.rough(&mut witness, [time, time + ahead]) {
                return Err(too_fast(self.balance.circuit.circuit(), row, time).into());
            }
        }
        Ok(step)
    }

    /// One step of both stages.
    fn step(&mut self, from: &Moment, step: f64) -> SimResult<Moment> {
        let rate = 1.0 / (STAGE * step);
        let middle = from.time + STAGE * step;
        let mut state = from.state.clone();
        self.predict(&mut state, middle, None);
        let first = self.stage(state, middle, rate, from.charges.clone())?;
        // The charges plus what the first stage says about their change.
        let share = (1.0 - STAGE) / STAGE;
        let each = from.charges.iter().zip(&first.charges);
        let before = each.map(|(from, first)| from + share * (first - from)).collect();
        let end = from.time + step;
        let mut state = first.state.clone();
        self.predict(&mut state, end, Some(&first));
        self.stage(state, end, rate, before)
    }

    fn stage(
        &mut self,
        mut state: State,
        time: f64,
        rate: f64,
        before: Vec<f64>,
    ) -> SimResult<Moment> {
        self.balance.circuit.move_signals(time, &self.periods);
        self.balance.linearised.harmonics.growth = rate;
        self.balance.before = before;
        let full = self.balance.circuit.full();
        self.balance.solve(&mut state, &full)?;
        let charges = self.balance.charges(&state)?;
        Ok(Moment { time, state, charges })
    }

    /// Guesses the components at `time` from the parabola or the line through the last results, with
    /// that of the first stage among them.
    fn predict(&self, state: &mut State, time: f64, stage: Option<&Moment>) {
        let stage = stage.map(|stage| (stage.time, &stage.state.components));
        let past = self.past.iter().map(|(time, components)| (*time, components));
        let known: Vec<(f64, &Vec<f64>)> = stage.into_iter().chain(past).take(3).collect();
        if known.len() < 2 {
            return;
        }
        let factors: Vec<f64> = known.iter().map(|(own, _)| lagrange(&known, *own, time)).collect();
        for (at, value) in state.components.iter_mut().enumerate() {
            *value = factors.iter().zip(&known).map(|(factor, (_, x))| factor * x[at]).sum();
        }
    }

    /// The error of a step in tolerances, once there are enough steps to tell.
    fn error(&mut self, next: &Moment) -> Option<f64> {
        let size = next.state.components.len() / self.sizes.len();
        for (most, signal) in self.sizes.iter_mut().zip(next.state.components.chunks(size)) {
            *most = most.max(largest(signal));
        }
        let [(t1, x1), (t2, x2), (t3, x3)] = &self.past[..] else { return None };
        let (t0, x0) = (next.time, &next.state.components);
        let circuit = self.balance.circuit.circuit();
        let tolerances = Tolerances::new(&circuit.options);
        let unknowns = circuit.topology.unknowns[1..].iter().zip(&self.sizes);
        let mut worst = 0.0;
        for (signal, (info, &most)) in unknowns.enumerate() {
            let allowed = tolerances.of_unknown(info, most);
            for at in signal * size..(signal + 1) * size {
                // Divided differences, the last of which is a sixth of the third derivative.
                let near = [(x0[at] - x1[at]) / (t0 - t1), (x1[at] - x2[at]) / (t1 - t2)];
                let far = (x2[at] - x3[at]) / (t2 - t3);
                let second = [(near[0] - near[1]) / (t0 - t2), (near[1] - far) / (t1 - t3)];
                let third = 6.0 * (second[0] - second[1]) / (t0 - t3);
                worst = f64::max(worst, (ERROR * (t0 - t1).powi(3) * third).abs() / allowed);
            }
        }
        Some(worst)
    }

    fn remember(&mut self, moment: &Moment) {
        self.past.insert(0, (moment.time, moment.state.components.clone()));
        self.past.truncate(3);
    }
}

/// The factor of the value at `own` in the polynomial through all `known` ones, at `time`.
pub(super) fn lagrange<T>(known: &[(f64, T)], own: f64, time: f64) -> f64 {
    let others = known.iter().map(|(other, _)| *other).filter(|other| *other != own);
    others.map(|other| (time - other) / (own - other)).product()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_constant_of_the_error_belongs_to_the_method() {
        // For x' = a x the method is (1 + (1 - 2 s) z) / (1 - s z)^2 with z = a h.
        let z: f64 = 1e-2;
        let step = (1.0 + (1.0 - 2.0 * STAGE) * z) / (1.0 - STAGE * z).powi(2);
        let error = (step - z.exp()) / z.powi(3);
        assert!((error.abs() - ERROR).abs() < 2e-3, "{error}");
    }
}
