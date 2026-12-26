//! Whether a circuit really oscillates the way that harmonic balance says.
//!
//! With too few harmonics the equations of a relaxation oscillator have
//! solutions that the circuit does not have, and the estimates of the error,
//! which look only near the solution, can be small there. So a short transient
//! analysis starts from a point of the solution. It stays there only if this is
//! an oscillation of the circuit.

use std::f64::consts::TAU;

use num_complex::Complex64;
use ohmic_base::{Lack, SimError, SimResult};
use ohmic_device::Probe;
use ohmic_engine::toolkit::is_recoverable;

use super::newton::{Balance, State};
use super::oscillator::{observe, rises};
use super::settling::Settling;

/// Time steps in a period, or more if the solution has more points.
const STEPS: usize = 256;
/// More steps for a second look, if the first one differs.
const FINER: usize = 4;
/// Periods until the oscillation shows whether it stays.
const PERIODS: usize = 4;
/// Most periods, for one that is much slower than the solution says.
const MOST_PERIODS: usize = 24;
/// The difference that deserves a warning.
const NOTABLE: f64 = 0.01;
/// The difference that makes the solution another one than that of the circuit.
const WRONG: f64 = 0.1;

/// An oscillation as the observed quantity shows it.
struct Motion {
    frequency: f64,
    amplitude: f64,
}

/// Compares a solution with the motion of the circuit. Returns what deserves a
/// warning.
pub(super) fn confirm(balance: &Balance<'_>, state: &State) -> SimResult<Option<Lack>> {
    let Some(observed) = balance.oscillator else { return Ok(None) };
    let expected = Motion { frequency: state.frequency, amplitude: balance.amplitude(state).abs() };
    let mut steps = STEPS.max(state.points.len());
    let mut difference = 0.0;
    let mut seen = None;
    for _ in 0..2 {
        seen = match follow(balance, state, observed, steps) {
            Err(error) if is_recoverable(&error) => return Ok(Some(Lack::Check)),
            seen => seen?,
        };
        difference = seen.as_ref().map_or(f64::INFINITY, |seen| {
            let apart = |a: f64, b: f64| (a / b - 1.0).abs();
            apart(seen.frequency, expected.frequency).max(apart(seen.amplitude, expected.amplitude))
        });
        if difference < NOTABLE {
            return Ok(None);
        }
        steps *= FINER;
    }
    if difference < WRONG {
        return Ok(Some(Lack::Motion));
    }
    let found = seen.map_or_else(
        || "does not go on".to_owned(),
        |seen| {
            format!(
                "goes over to {:.4e} Hz with an amplitude of {:.3e}",
                seen.frequency, seen.amplitude
            )
        },
    );
    Err(SimError::Request(format!(
        "harmonic balance found an oscillation of {:.4e} Hz with an amplitude of {:.3e}, but in a \
         transient analysis it {found}; ask for more harmonics, or use `.pss`",
        expected.frequency, expected.amplitude
    )))
}

/// The motion that follows from the first point of the solution. Returns nothing
/// if it dies out.
fn follow(
    balance: &Balance<'_>,
    state: &State,
    observed: Probe,
    steps: usize,
) -> SimResult<Option<Motion>> {
    let start = balance.circuit.start();
    let mut settling = Settling::new(balance.circuit.circuit(), state.points[0].clone(), start)?;
    let step = 1.0 / state.frequency / steps as f64;
    let (mut times, mut values) = (Vec::new(), Vec::new());
    for period in 0..MOST_PERIODS {
        for k in 1..=steps {
            settling.step(start + (period * steps + k) as f64 * step, balance.cancel)?;
            times.push(settling.time);
            values.push(observe(observed, &settling.point.x));
        }
        if period + 1 < PERIODS {
            continue;
        }
        if let &[.., _, from, to] = &rises(&times, &values)[..] {
            let frequency = 1.0 / (to - from);
            return Ok(Some(Motion {
                frequency,
                amplitude: fundamental(&times, &values, from, to),
            }));
        }
    }
    Ok(None)
}

/// The amplitude of the fundamental between two times a period apart.
fn fundamental(times: &[f64], values: &[f64], from: f64, to: f64) -> f64 {
    let first = times.partition_point(|&time| time < from);
    let end = times.partition_point(|&time| time < to);
    // At its ends, a period of rises is at the same value.
    let turned = |k: usize| values[k] * Complex64::cis(-TAU * (times[k] - from) / (to - from));
    let sum: Complex64 = (first..end).map(turned).sum();
    2.0 * sum.norm() / (end - first).max(1) as f64
}
