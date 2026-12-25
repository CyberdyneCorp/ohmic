//! The points of a frequency sweep.

use ohmic_base::{SimError, SimResult};
use ohmic_device::{FrequencySweep, SweepScale};

/// A point this close above the last frequency, relative to the spacing, is
/// the last frequency with rounding error.
const ROUNDING: f64 = 1e-9;
/// Longest sweep that is not taken for a typing error.
const MOST_POINTS: f64 = 1e8;

/// Lists the frequencies of a sweep in hertz, in ascending order.
///
/// With `fit_end`, a logarithmic sweep of a decade or more is stretched to a
/// whole number of steps so that it ends exactly at the last frequency, as
/// ngspice does for `.ac`. Otherwise the ratio between points is exact and
/// the sweep ends at the last point within the range, as for `.noise`.
pub(crate) fn points(sweep: &FrequencySweep, fit_end: bool) -> SimResult<Vec<f64>> {
    let FrequencySweep { scale, points, start, stop } = *sweep;
    let reject = |message: String| Err(SimError::Request(message));
    if points == 0 {
        return reject("a frequency sweep needs at least one point".to_owned());
    }
    if !(start.is_finite() && stop.is_finite() && start >= 0.0 && stop >= start) {
        return reject(format!(
            "a frequency sweep must go up from a frequency that is not negative, not from \
             {start} Hz to {stop} Hz"
        ));
    }
    if stop == start {
        return Ok(vec![start]);
    }
    let per_step = match scale {
        SweepScale::Linear => {
            let count = points.max(2) - 1;
            let step = (stop - start) / f64::from(count);
            let last = if points == 1 { 0 } else { count };
            return Ok((0..=last)
                .map(|k| if k == count { stop } else { step.mul_add(f64::from(k), start) })
                .collect());
        }
        SweepScale::Decade => std::f64::consts::LN_10 / f64::from(points),
        SweepScale::Octave => std::f64::consts::LN_2 / f64::from(points),
    };
    if start == 0.0 {
        return reject("a logarithmic frequency sweep cannot start at 0 Hz".to_owned());
    }
    let span = (stop / start).ln();
    let steps = (span / per_step + ROUNDING).floor();
    if steps >= MOST_POINTS {
        return reject(format!("the frequency sweep has {steps:e} points"));
    }
    let stretched = fit_end && scale == SweepScale::Decade && stop >= 10.0 * start;
    let ratio = if stretched { span / steps } else { per_step };
    let ends_at_stop = (steps * ratio - span).abs() <= ROUNDING * ratio;
    let count = steps as u32;
    Ok((0..=count)
        .map(
            |k| {
                if k == count && ends_at_stop { stop } else { start * (f64::from(k) * ratio).exp() }
            },
        )
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sweep(scale: SweepScale, points: u32, start: f64, stop: f64) -> FrequencySweep {
        FrequencySweep { scale, points, start, stop }
    }

    #[test]
    fn decades_include_both_ends() {
        let list = points(&sweep(SweepScale::Decade, 10, 1.0, 1e3), true).unwrap();
        assert_eq!(list.len(), 31);
        assert_eq!((list[0], list[30]), (1.0, 1e3));
        assert!((list[10] / 10.0 - 1.0).abs() < 1e-14);
        // Not a whole number of steps: ngspice takes 33 steps from 1 to 2000.
        let list = points(&sweep(SweepScale::Decade, 10, 1.0, 2e3), true).unwrap();
        assert_eq!((list.len(), list[33]), (34, 2e3));
        let list = points(&sweep(SweepScale::Decade, 10, 1.0, 2e3), false).unwrap();
        assert_eq!(list.len(), 34);
        assert!((list[33] / 10f64.powf(3.3) - 1.0).abs() < 1e-13);
    }

    #[test]
    fn octaves_and_lines() {
        let list = points(&sweep(SweepScale::Octave, 1, 1.0, 9.0), true).unwrap();
        assert_eq!(list.len(), 4);
        assert!((list[3] - 8.0).abs() < 1e-12);
        let list = points(&sweep(SweepScale::Linear, 5, 0.0, 1.0), true).unwrap();
        assert_eq!(list, [0.0, 0.25, 0.5, 0.75, 1.0]);
        assert_eq!(points(&sweep(SweepScale::Linear, 1, 3.0, 9.0), true).unwrap(), [3.0]);
        assert_eq!(points(&sweep(SweepScale::Linear, 2, 3.0, 9.0), true).unwrap(), [3.0, 9.0]);
        assert_eq!(points(&sweep(SweepScale::Decade, 5, 7.0, 7.0), true).unwrap(), [7.0]);
    }

    #[test]
    fn impossible_sweeps_are_rejected() {
        for bad in [
            sweep(SweepScale::Decade, 0, 1.0, 10.0),
            sweep(SweepScale::Decade, 5, 0.0, 10.0),
            sweep(SweepScale::Octave, 5, 10.0, 1.0),
            sweep(SweepScale::Linear, 5, -1.0, 1.0),
            sweep(SweepScale::Linear, 5, 1.0, f64::NAN),
        ] {
            assert!(points(&bad, true).is_err(), "{bad:?}");
        }
    }
}
