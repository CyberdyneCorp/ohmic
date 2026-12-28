//! Derivatives, integrals and other functions that need the scale.

use num_complex::Complex64;

use crate::value::{Data, Vector};

/// The derivative of `x` by its scale. Each value comes from the parabola
/// through three neighbouring points, as in ngspice.
pub(super) fn derivative(x: &Vector, scale: &[f64]) -> Result<Vector, String> {
    let count = x.len();
    if count < 3 {
        return Err("`deriv` needs at least three points".to_owned());
    }
    let slope = |values: &[f64]| -> Vec<f64> {
        (0..count)
            .map(|at| {
                let middle = at.clamp(1, count - 2);
                parabola_slope(
                    [scale[middle - 1], scale[middle], scale[middle + 1]],
                    [values[middle - 1], values[middle], values[middle + 1]],
                    scale[at],
                )
            })
            .collect()
    };
    Ok(x.with(match &x.data {
        Data::Real(values) => Data::Real(slope(values)),
        Data::Complex(values) => {
            let re = slope(&values.iter().map(|value| value.re).collect::<Vec<_>>());
            let im = slope(&values.iter().map(|value| value.im).collect::<Vec<_>>());
            Data::Complex(re.into_iter().zip(im).map(|(re, im)| Complex64::new(re, im)).collect())
        }
    }))
}

/// The slope at `x` of the parabola through three points. A nested sweep or a
/// jump repeats a scale value; the slope is then infinite or not a number.
fn parabola_slope(t: [f64; 3], y: [f64; 3], x: f64) -> f64 {
    let first = (y[1] - y[0]) / (t[1] - t[0]);
    let second = (y[2] - y[1]) / (t[2] - t[1]);
    first + (second - first) / (t[2] - t[0]) * (2.0 * x - t[0] - t[1])
}

/// The integral from the first point, by the trapezoidal rule.
pub(super) fn integral(x: &Vector, scale: &[f64]) -> Result<Vector, String> {
    let mut total = Complex64::ZERO;
    let mut values = vec![total];
    for at in 1..x.len() {
        let mean = (x.data.extended(at - 1) + x.data.extended(at)) / 2.0;
        total += mean * (scale[at] - scale[at - 1]);
        values.push(total);
    }
    Ok(x.with(if x.data.is_complex() {
        Data::Complex(values)
    } else {
        Data::Real(values.into_iter().map(|value| value.re).collect())
    }))
}

/// `-d phase / d omega` in seconds, for a frequency scale in hertz.
pub(super) fn group_delay(x: &Vector, scale: &[f64]) -> Result<Vector, String> {
    if !x.data.is_complex() {
        return Err("`group_delay` needs complex values, as from `ac`".to_owned());
    }
    let phase = x.with(Data::Real(unwrapped(x.data.iter().map(|value| value.arg()))));
    let slope = derivative(&phase, scale)?.data.reals();
    Ok(x.with(Data::Real(slope.into_iter().map(|v| -v / std::f64::consts::TAU).collect())))
}

/// Removes jumps of a whole turn from angles in radians.
pub(super) fn unwrapped(angles: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut last = None;
    angles
        .map(|angle| {
            let turns = ((angle - last.unwrap_or(angle)) / std::f64::consts::TAU).round();
            let unwrapped = angle - turns * std::f64::consts::TAU;
            last = Some(unwrapped);
            unwrapped
        })
        .collect()
}

/// The values at the points `to`, between the points (`from`, `values`) by
/// straight lines, and the end values outside of them.
pub(crate) fn interpolated(from: &[f64], values: &[f64], to: &[f64]) -> Vec<f64> {
    let last = from.len().min(values.len()).saturating_sub(1);
    let falling = from.first() > from.get(last);
    let mut at = 0;
    let before = |a: f64, b: f64| if falling { a > b } else { a < b };
    to.iter()
        .map(|&x| {
            // Most scales grow, so the search goes on from the last point.
            if at > 0 && before(x, from[at]) {
                at = 0;
            }
            while at < last && !before(x, from[at + 1]) {
                at += 1;
            }
            if at == last || !before(from[at], x) {
                return values[at];
            }
            let part = (x - from[at]) / (from[at + 1] - from[at]);
            values[at] + part * (values[at + 1] - values[at])
        })
        .collect()
}

/// The mean over the time `window` around each point, of the part that lies within the results.
pub(super) fn moving_mean(x: &Vector, scale: &[f64], window: f64) -> Result<Vector, String> {
    let (Some(&first), Some(&last)) = (scale.first(), scale.last()) else {
        return Err("there are no values to average".to_owned());
    };
    if !(window > 0.0 && last > first) {
        return Err("`mtimeavg` needs a time scale and a window longer than zero".to_owned());
    }
    let total = integral(x, scale)?.data.reals();
    let values = x.data.reals();
    // The integral up to a time inside a step, along a straight line.
    let until = |time: f64| {
        let after = scale.partition_point(|&at| at <= time).clamp(1, scale.len() - 1);
        let (from, to) = (scale[after - 1], scale[after]);
        let step = time - from;
        let slope = if to > from { (values[after] - values[after - 1]) / (to - from) } else { 0.0 };
        total[after - 1] + step * (values[after - 1] + slope * step / 2.0)
    };
    let mean = |&time: &f64| {
        let (from, to) = ((time - window / 2.0).max(first), (time + window / 2.0).min(last));
        (until(to) - until(from)) / (to - from)
    };
    Ok(x.with(Data::Real(scale.iter().map(mean).collect())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parabola_has_an_exact_derivative() {
        let scale = [0.0, 1.0, 3.0, 4.0, 7.0];
        let square = Vector::real(scale.iter().map(|x| x * x).collect());
        let slopes = derivative(&square, &scale).unwrap().data.reals();
        for (slope, x) in slopes.iter().zip(scale) {
            assert!((slope - 2.0 * x).abs() < 1e-12, "{slope} at {x}");
        }
        assert!(derivative(&Vector::real(vec![1.0, 2.0]), &scale).is_err());
    }

    #[test]
    fn a_moving_mean_is_exact_for_straight_lines() {
        let scale = [0.0, 0.5, 1.0, 3.0, 4.0];
        let line = Vector::real(scale.map(|t| 1.0 + 2.0 * t).to_vec());
        let mean = moving_mean(&line, &scale, 1.0).unwrap().data.reals();
        // At both ends only half of the window lies within the results.
        for (found, expected) in mean.iter().zip([1.5, 2.0, 3.0, 7.0, 8.5]) {
            assert!((found - expected).abs() < 1e-14, "{mean:?}");
        }
        assert!(moving_mean(&line, &scale, 0.0).is_err());
    }

    #[test]
    fn integrals_accumulate() {
        let line = Vector::real(vec![0.0, 1.0, 3.0]);
        assert_eq!(integral(&line, &[0.0, 1.0, 3.0]).unwrap().data.reals(), [0.0, 0.5, 4.5]);
    }

    #[test]
    fn a_pure_delay_has_a_constant_group_delay() {
        let scale: Vec<f64> = (0..50).map(|at| 10.0 * f64::from(at)).collect();
        let delay = 0.013;
        let values = scale.iter().map(|f| Complex64::cis(-std::f64::consts::TAU * f * delay));
        let x = Vector::new("", Data::Complex(values.collect()));
        for value in group_delay(&x, &scale).unwrap().data.reals() {
            assert!((value - delay).abs() < 1e-12, "{value}");
        }
    }

    #[test]
    fn interpolation_follows_the_scale_in_both_directions() {
        let to = [-1.0, 0.5, 2.0, 1.5, 9.0];
        assert_eq!(
            interpolated(&[0.0, 1.0, 2.0], &[0.0, 10.0, 30.0], &to),
            [0.0, 5.0, 30.0, 20.0, 30.0]
        );
        assert_eq!(interpolated(&[2.0, 1.0, 0.0], &[30.0, 10.0, 0.0], &[1.5, 0.5]), [20.0, 5.0]);
    }
}
