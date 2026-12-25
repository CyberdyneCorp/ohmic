//! Finding values at a point of the scale.

use std::ops::Range;

/// Splits `x` into the longest runs that only rise or only fall. Equal
/// neighbours stay together. A nested sweep, whose scale jumps back for each
/// outer step, gives one run per step; a value that is not a number ends a run.
#[must_use]
pub fn monotonic_runs(x: &[f64]) -> Vec<Range<usize>> {
    let mut runs = Vec::new();
    let mut start = 0;
    let mut falling = None;
    for (i, pair) in x.windows(2).enumerate() {
        let continues = match pair[1].partial_cmp(&pair[0]) {
            None => false,
            Some(std::cmp::Ordering::Equal) => true,
            Some(order) => *falling.get_or_insert(order.is_lt()) == order.is_lt(),
        };
        if !continues {
            runs.push(start..i + 1);
            start = i + 1;
            falling = None;
        }
    }
    if start < x.len() {
        runs.push(start..x.len());
    }
    runs
}

/// Whether a monotonic `x` falls from its first to its last value.
pub(crate) fn is_falling(x: &[f64]) -> bool {
    matches!((x.first(), x.last()), (Some(first), Some(last)) if last < first)
}

/// The index of the first sample at or past `at` in the direction of `x`.
fn first_reaching(x: &[f64], at: f64) -> usize {
    if is_falling(x) {
        x.partition_point(|&value| value > at)
    } else {
        x.partition_point(|&value| value < at)
    }
}

/// The value of `y` at `at`, by straight-line interpolation between samples.
///
/// `x` must rise or fall throughout; split it with [`monotonic_runs`]
/// otherwise. Where `x` repeats, as at a jump, the first sample counts.
/// Returns `None` outside the range of `x`.
#[must_use]
pub fn interpolate(x: &[f64], y: &[f64], at: f64) -> Option<f64> {
    let after = first_reaching(x, at);
    let (x1, y1) = (*x.get(after)?, *y.get(after)?);
    if x1 == at {
        return Some(y1);
    }
    let before = after.checked_sub(1)?;
    let (x0, y0) = (x[before], y[before]);
    let value = y0 + (y1 - y0) * ((at - x0) / (x1 - x0));
    (!at.is_nan()).then_some(value)
}

/// The index of the sample whose `x` is closest to `at`; the earlier one when
/// two are equally close. `x` must rise or fall throughout. Returns `None` for
/// an empty column or when `at` is not a number.
#[must_use]
pub fn nearest(x: &[f64], at: f64) -> Option<usize> {
    if x.is_empty() || at.is_nan() {
        return None;
    }
    let after = first_reaching(x, at);
    let Some(before) = after.checked_sub(1) else { return Some(0) };
    match x.get(after) {
        Some(next) if (next - at).abs() < (at - x[before]).abs() => Some(after),
        _ => Some(before),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_split_nested_sweeps() {
        let runs = |x: &[f64]| {
            monotonic_runs(x).iter().map(|run| (run.start, run.end)).collect::<Vec<_>>()
        };
        assert!(runs(&[]).is_empty());
        assert_eq!(runs(&[1.0]), [(0, 1)]);
        assert_eq!(runs(&[0.0, 1.0, 1.0, 2.0]), [(0, 4)]);
        assert_eq!(runs(&[0.0, 1.0, 2.0, 0.0, 1.0, 2.0]), [(0, 3), (3, 6)]);
        assert_eq!(runs(&[2.0, 1.0, 0.0, 2.0, 1.0]), [(0, 3), (3, 5)]);
        assert_eq!(runs(&[0.0, f64::NAN, 1.0, 2.0]), [(0, 1), (1, 2), (2, 4)]);
    }

    #[test]
    fn interpolation_works_in_both_directions() {
        let (x, y) = ([0.0, 1.0, 3.0], [0.0, 10.0, -10.0]);
        assert_eq!(interpolate(&x, &y, 0.0), Some(0.0));
        assert_eq!(interpolate(&x, &y, 0.25), Some(2.5));
        assert_eq!(interpolate(&x, &y, 2.0), Some(0.0));
        assert_eq!(interpolate(&x, &y, 3.0), Some(-10.0));
        assert_eq!(interpolate(&x, &y, 3.1), None);
        assert_eq!(interpolate(&x, &y, -0.1), None);
        assert_eq!(interpolate(&x, &y, f64::NAN), None);
        let (x, y) = ([3.0, 1.0, 0.0], [-10.0, 10.0, 0.0]);
        assert_eq!(interpolate(&x, &y, 0.25), Some(2.5));
        assert_eq!(interpolate(&x, &y, 3.5), None);
    }

    #[test]
    fn a_repeated_scale_value_uses_the_first_sample() {
        assert_eq!(interpolate(&[0.0, 1.0, 1.0, 2.0], &[0.0, 1.0, 5.0, 5.0], 1.0), Some(1.0));
        assert_eq!(interpolate(&[], &[], 1.0), None);
        assert_eq!(interpolate(&[1.0], &[7.0], 1.0), Some(7.0));
    }

    #[test]
    fn nearest_clamps_to_the_ends() {
        let x = [0.0, 1.0, 3.0];
        for (at, index) in [(-5.0, 0), (0.4, 0), (0.5, 0), (0.6, 1), (2.1, 2), (9.0, 2)] {
            assert_eq!(nearest(&x, at), Some(index), "{at}");
        }
        assert_eq!(nearest(&[3.0, 1.0, 0.0], 2.5), Some(0));
        assert_eq!(nearest(&[], 0.0), None);
        assert_eq!(nearest(&x, f64::NAN), None);
    }
}
