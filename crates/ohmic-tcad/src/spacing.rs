//! Steps of a mesh that grow from a dense end, or from two of them towards the middle.
//!
//! The first step is exact, and the growth differs a little from the ratio that is asked
//! for, so that a whole number of steps fits. Which number that is follows ngspice 47 as far as
//! its meshes tell: of random ones, 7 of 250 with two dense ends have another number of nodes,
//! and 35 of 339 with a largest step have one node more or less.

/// How the steps between two lines are given. Lengths are in um.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Grading {
    /// The growth from one step to the next, at least 1.
    pub(crate) ratio: f64,
    /// The step at each end, if given.
    pub(crate) ends: [Option<f64>; 2],
    pub(crate) largest: Option<f64>,
}

/// Steps of a kind: the first, their number and their growth.
#[derive(Clone, Copy, Debug)]
struct Growth {
    first: f64,
    count: i32,
    ratio: f64,
}

/// The most steps of the largest size between two lines.
const MOST_STEPS: f64 = 1e4;
/// How many numbers around the ideal one are tried.
const NEARBY: i32 = 4;
/// How far a step may be off a limit, relative to it.
const ROUNDING: f64 = 1e-4;
/// How much worse a growth above the ratio is than one as far below it. Measured.
const EXCESS: f64 = 4.0;

/// The cost of steps that meet with a greater difference than from each to the next.
const ROUGH: f64 = 1e6;

/// `1 + ratio + ... `, with `count` terms.
fn sum(ratio: f64, count: i32) -> f64 {
    let power = ratio.ln();
    if power == 0.0 {
        f64::from(count)
    } else {
        (f64::from(count) * power).exp_m1() / power.exp_m1()
    }
}

/// How many steps from `first` on fill `width` with a ratio.
fn ideal_count(first: f64, width: f64, ratio: f64) -> f64 {
    if ratio == 1.0 { width / first } else { (width / first * (ratio - 1.0)).ln_1p() / ratio.ln() }
}

/// The ratio with which steps of one or two ends fill the width.
fn fit(width: f64, ends: &[(f64, i32)]) -> Option<f64> {
    let filled =
        |ratio: f64| ends.iter().map(|(first, count)| first * sum(ratio, *count)).sum::<f64>();
    let (mut low, mut high) = (1e-3, 1e3);
    if filled(low) > width || filled(high) < width {
        return None;
    }
    for _ in 0..80 {
        let middle = f64::sqrt(low * high);
        *(if filled(middle) < width { &mut low } else { &mut high }) = middle;
    }
    Some(f64::sqrt(low * high))
}

impl Growth {
    fn steps(self) -> impl DoubleEndedIterator<Item = f64> {
        (0..self.count).map(move |index| self.first * self.ratio.powi(index))
    }

    fn last(self) -> f64 {
        self.first * self.ratio.powi(self.count - 1)
    }
}

/// The best of some choices, each with its cost.
fn best<T>(choices: impl Iterator<Item = (f64, T)>) -> Option<T> {
    choices.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, choice)| choice)
}

/// Numbers of steps around an ideal one.
fn around(count: f64, distance: i32) -> impl Iterator<Item = i32> + Clone {
    let floor = (count + 1e-9).floor() as i32;
    (floor - distance).max(1)..=floor + distance + 1
}

fn from_one_end(first: f64, width: f64, ratio: f64) -> Option<Vec<f64>> {
    let choices = around(ideal_count(first, width, ratio), 0).filter_map(|count| {
        let found = fit(width, &[(first, count)]).filter(|_| count > 1)?;
        let excess = found - ratio;
        Some((if excess > 0.0 { EXCESS * excess } else { -excess }, (count, found)))
    });
    let (count, ratio) = best(choices)?;
    Some(Growth { first, count, ratio }.steps().collect())
}

/// Growth from one end up to the largest step, and then steps of that size.
fn up_to(largest: f64, first: f64, width: f64, ratio: f64) -> Option<Vec<f64>> {
    let most = (width / largest) as i32;
    let choices = (0..=most).flat_map(|equal| {
        let rest = width - f64::from(equal) * largest;
        // Up to the largest step, growth cannot be faster than this.
        let fastest = if rest > largest { (rest - first) / (rest - largest) } else { ratio };
        let ideal = ideal_count(first, rest.max(first), ratio.min(fastest));
        around(ideal, NEARBY).filter_map(move |count| {
            let found = fit(rest, &[(first, count)])?;
            let last = Growth { first, count, ratio: found }.last();
            let is_even = equal == 0 || largest / last <= found * (1.0 + ROUNDING);
            let is_allowed =
                last <= largest * (1.0 + ROUNDING) && found >= 1.0 - ROUNDING && is_even;
            is_allowed.then_some(((found - ratio).abs(), (count, found, equal)))
        })
    });
    let (count, ratio, equal) = best(choices)?;
    let growing = Growth { first, count, ratio }.steps();
    Some(growing.chain((0..equal).map(|_| largest)).collect())
}

/// Growth from both ends with one ratio. The two steps that meet differ by no more than that,
/// if there is such a choice.
fn from_both_ends([left, right]: [f64; 2], width: f64, ratio: f64) -> Option<Vec<f64>> {
    let peak = (width * (ratio - 1.0) + left + right) / (2.0 * ratio);
    let ideal = |first: f64| {
        if ratio == 1.0 { width / (left + right) } else { (peak / first).ln() / ratio.ln() + 1.0 }
    };
    let choices = around(ideal(left), NEARBY).flat_map(|from_left| {
        around(ideal(right), NEARBY).filter_map(move |from_right| {
            let found = fit(width, &[(left, from_left), (right, from_right)])?;
            let last = |first, count| Growth { first, count, ratio: found }.last();
            let jump = (last(left, from_left) / last(right, from_right)).ln().abs();
            let is_smooth = found >= 1.0 - ROUNDING && jump <= found.ln() + ROUNDING;
            let penalty = if is_smooth { 0.0 } else { ROUGH + jump };
            Some((penalty + (found - ratio).abs(), (from_left, from_right, found)))
        })
    });
    let (from_left, from_right, ratio) = best(choices)?;
    let rising = Growth { first: left, count: from_left, ratio }.steps();
    Some(rising.chain(Growth { first: right, count: from_right, ratio }.steps().rev()).collect())
}

/// The steps from left to right that fill a width.
pub(crate) fn steps(width: f64, grading: Grading) -> Result<Vec<f64>, String> {
    let Grading { ratio, ends, largest } = grading;
    let ratio = ratio.max(1.0);
    // Growing steps may start much smaller.
    if let Some(step) = largest.filter(|step| width / step > MOST_STEPS) {
        return Err(format!("steps of {step} um are too small for a width of {width} um"));
    }
    let found = match (ends, largest) {
        ([None, None], None) => {
            return Err("`ratio` needs `h.start` or `h.end`".to_owned());
        }
        ([Some(_), Some(_)] | [None, None], Some(_)) => {
            return Err("`h.max` needs one of `h.start` and `h.end`".to_owned());
        }
        ([Some(left), Some(right)], None) => from_both_ends([left, right], width, ratio),
        ([Some(first), None] | [None, Some(first)], _) if (first / width - 1.0).abs() < 1e-9 => {
            Some(vec![width])
        }
        ([Some(first), None] | [None, Some(first)], largest) => {
            let steps = match largest {
                Some(largest) if first > largest => {
                    return Err(format!(
                        "the step {first} at the end is above `h.max` = {largest}"
                    ));
                }
                Some(largest) => up_to(largest, first, width, ratio),
                None => from_one_end(first, width, ratio),
            };
            steps.map(|mut steps| {
                if ends[0].is_none() {
                    steps.reverse();
                }
                steps
            })
        }
    };
    found.ok_or_else(|| {
        format!("no steps with these `h` and a `ratio` of about {ratio} fill {width} um")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(width: f64, ratio: f64, ends: [Option<f64>; 2], largest: Option<f64>) -> Vec<f64> {
        let found = steps(width, Grading { ratio, ends, largest }).unwrap();
        assert!((found.iter().sum::<f64>() / width - 1.0).abs() < 1e-9, "{found:?}");
        found
    }

    #[track_caller]
    fn close(found: &[f64], expected: &[f64]) {
        assert_eq!(found.len(), expected.len(), "{found:?}");
        for (found, expected) in found.iter().zip(expected) {
            assert!((found - expected).abs() < 2e-5, "{found} is not {expected}");
        }
    }

    /// The nodes that ngspice 47 writes.
    #[test]
    fn the_steps_from_one_end_are_those_of_ngspice() {
        let found = of(1.0, 1.3, [Some(0.1), None], None);
        close(&found, &[0.1, 0.12028, 0.14467, 0.17401, 0.2093, 0.25174]);
        let found = of(1.0, 1.5, [Some(0.1), None], None);
        close(&found, &[0.1, 0.13524, 0.1829, 0.24735, 0.33451]);
        // Without growth only a few steps fit, and a ratio below 1 counts as 1.
        let found = of(1.0, 0.8, [Some(0.3), None], None);
        close(&found, &[0.3, 0.26385, 0.23206, 0.20409]);
        close(&of(1.0, 1.0, [None, Some(0.6)], None), &[0.4, 0.6]);
        close(&of(1.0, 1.0, [Some(0.1), None], Some(0.15)), &[0.1; 10]);
    }

    #[test]
    fn the_steps_from_both_ends_are_those_of_ngspice() {
        let found = of(1.0, 1.0, [Some(0.15), Some(0.15)], None);
        close(&found, &[0.15, 0.16609, 0.18391, 0.18391, 0.16609, 0.15]);
        let found = of(1.0, 1.0, [Some(0.1), Some(0.25)], None);
        close(&found, &[0.1, 0.1204, 0.14496, 0.17452, 0.21012, 0.25]);
    }

    /// How many steps grow and how many have the largest size. The first four are in the
    /// examples `pebjt.lib` of ngspice.
    #[test]
    fn growth_ends_at_the_largest_step_as_in_ngspice() {
        for (width, first, largest, ratio, growing, equal) in [
            (0.15, 1e-4, 4e-3, 1.2, 21, 32),
            (1.15, 1e-4, 4e-3, 1.2, 21, 282),
            (0.2, 1e-4, 4e-3, 1.2, 20, 45),
            (1.1, 1e-4, 4e-3, 1.2, 20, 270),
            (2.5, 0.05, 0.2, 1.5, 5, 10),
            (0.5, 0.05, 0.1, 1.5, 3, 3),
            (0.35, 0.01, 0.2, 1.5, 7, 0),
        ] {
            let found = of(width, ratio, [None, Some(first)], Some(largest));
            let is_largest = |step: &&f64| (**step / largest - 1.0).abs() < 1e-6;
            let at_most = found.iter().take_while(is_largest).count();
            assert_eq!((found.len() - at_most, at_most), (growing, equal), "{width} {first}");
        }
    }

    #[test]
    fn impossible_steps_are_refused() {
        let error = |ends, largest| steps(1.0, Grading { ratio: 1.5, ends, largest }).unwrap_err();
        assert!(error([None, None], None).contains("`h.start` or `h.end`"));
        assert!(error([Some(0.1), Some(0.1)], Some(0.2)).contains("one of"));
        assert!(error([Some(0.3), None], Some(0.2)).contains("above `h.max`"));
        assert!(error([Some(2.0), None], None).contains("no steps"));
        assert!(error([Some(0.7), Some(0.7)], None).contains("no steps"));
        assert!(error([Some(1e-9), None], Some(1e-6)).contains("too small"));
    }
}
