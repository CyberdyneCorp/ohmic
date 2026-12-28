//! The functions of vectors that ngspice knows.

use num_complex::Complex64;
use ohmic_results::Quantity;

use super::calculus;
use super::eval::Context;
use super::operators::part_of;
use super::spectrum;
use crate::value::{Data, Vector};

type Outcome = Result<Vector, String>;

/// Calls a function with one argument. `None` means that there is no such function.
pub(super) fn call(name: &str, x: &Vector, cx: &mut Context<'_>) -> Option<Outcome> {
    if x.len() == 0 {
        return Some(Err(format!("`{name}` needs a vector with values")));
    }
    let found = elementary(name, x, cx.degrees)
        .or_else(|| parts(name, x, cx.degrees))
        .or_else(|| statistics(name, x).map(Ok))
        .or_else(|| generators(name, x))
        .or_else(|| random(name, x, cx).map(Ok));
    if found.is_some() {
        return found;
    }
    Some(match name {
        "deriv" => cx.scale(x).and_then(|scale| calculus::derivative(x, &scale)),
        "integ" => cx.scale(x).and_then(|scale| calculus::integral(x, &scale)),
        "interpolate" => interpolate(x, cx),
        "mtimeavg" => cx.scale(x).and_then(|scale| {
            let window = cx.average_window.clone()?.unwrap_or_else(|| {
                let span = scale.last().unwrap_or(&0.0) - scale.first().unwrap_or(&0.0);
                let window = span / 20.0;
                cx.warnings.push(format!(
                    "`mtimeavg` takes the mean over {window} s; `set mtimeavgwindow=` changes it"
                ));
                window
            });
            calculus::moving_mean(x, &scale, window)
        }),
        "group_delay" => cx.scale(x).and_then(|scale| calculus::group_delay(x, &scale)),
        "fft" => cx.window.clone().map(|window| {
            // Without a scale of the same length the samples just count.
            let places = cx.scale(x).unwrap_or_else(|_| (0..x.len()).map(|at| at as f64).collect());
            spectrum::forward(x, &places, window)
        }),
        // The spectrum does not tell how many samples it came from.
        "ifft" => Ok(spectrum::inverse(x, cx.plots.current().scale().map_or(0, Vector::len))),
        _ => return None,
    })
}

/// Applies a function of real numbers, or its complex counterpart.
fn map(x: &Vector, real: impl Fn(f64) -> f64, complex: impl Fn(Complex64) -> Complex64) -> Vector {
    x.with(match &x.data {
        Data::Real(values) => Data::Real(values.iter().map(|&value| real(value)).collect()),
        Data::Complex(values) => {
            Data::Complex(values.iter().map(|&value| complex(value)).collect())
        }
    })
}

/// Applies a function to the real and imaginary parts.
fn each_part(x: &Vector, each: impl Fn(f64) -> f64) -> Vector {
    map(x, &each, |value| Complex64::new(each(value.re), each(value.im)))
}

fn elementary(name: &str, x: &Vector, degrees: bool) -> Option<Outcome> {
    let turn = if degrees { std::f64::consts::PI / 180.0 } else { 1.0 };
    let outside = |allowed: fn(f64) -> bool| matches!(&x.data, Data::Real(values) if !values.iter().all(|&value| allowed(value)));
    let result = match name {
        "sin" => map(x, |v| (v * turn).sin(), |v| (v * turn).sin()),
        "cos" => map(x, |v| (v * turn).cos(), |v| (v * turn).cos()),
        "tan" => map(x, |v| (v * turn).tan(), |v| (v * turn).tan()),
        "sinh" => map(x, f64::sinh, |v| v.sinh()),
        "cosh" => map(x, f64::cosh, |v| v.cosh()),
        "tanh" => map(x, f64::tanh, |v| v.tanh()),
        // As in ngspice the inverse functions use the real part only.
        "atan" => x.with(Data::Real(x.data.iter().map(|v| v.re.atan() / turn).collect())),
        "atanh" if outside(|v| v.abs() < 1.0) => {
            return Some(Err("`atanh` needs values between -1 and 1".to_owned()));
        }
        "atanh" => map(x, f64::atanh, |v| v.atanh()),
        "exp" => map(x, f64::exp, |v| v.exp()),
        "ln" | "log" | "log10" if outside(|v| v >= 0.0) => {
            return Some(Err(format!("`{name}` needs values that are not negative")));
        }
        "ln" | "log" => map(x, f64::ln, |v| v.ln()),
        "log10" => map(x, f64::log10, |v| v.log10()),
        // One negative value makes the whole result complex.
        "sqrt" if outside(|v| v >= 0.0) => {
            x.with(Data::Complex(x.data.iter().map(|v| v.sqrt()).collect()))
        }
        "sqrt" => map(x, f64::sqrt, |v| v.sqrt()),
        "floor" => each_part(x, f64::floor),
        "ceil" => each_part(x, f64::ceil),
        "nint" => each_part(x, f64::round_ties_even),
        "pos" => each_part(x, |v| if v > 0.0 { 1.0 } else { 0.0 }),
        "j" => x.with(Data::Complex(x.data.iter().map(|v| v * Complex64::I).collect())),
        "conj" => map(x, |v| v, |v| v.conj()),
        _ => return None,
    };
    Some(Ok(result))
}

/// Real numbers taken from complex ones.
fn parts(name: &str, x: &Vector, degrees: bool) -> Option<Outcome> {
    let turn = if degrees { 180.0 / std::f64::consts::PI } else { 1.0 };
    let take =
        |each: &dyn Fn(Complex64) -> f64| x.with(Data::Real(x.data.iter().map(each).collect()));
    let mut result = match name {
        "mag" | "magnitude" | "abs" => take(&|v| v.norm()),
        "db" if x.data.iter().any(|v| v.norm() == 0.0) => {
            return Some(Err("`db` of zero is not defined".to_owned()));
        }
        "db" => take(&|v| 20.0 * v.norm().log10()),
        "real" | "re" => take(&|v| v.re),
        // ngspice returns real vectors unchanged.
        "imag" | "im" if x.data.is_complex() => take(&|v| v.im),
        "imag" | "im" => take(&|v| v.re),
        "ph" | "phase" if x.data.is_complex() => take(&|v| v.arg() * turn),
        "ph" | "phase" => take(&|_| 0.0),
        "cph" | "cphase" if x.data.is_complex() => {
            let phases = calculus::unwrapped(x.data.iter().map(|v| v.arg()));
            x.with(Data::Real(phases.into_iter().map(|v| v * turn).collect()))
        }
        "cph" | "cphase" => take(&|_| 0.0),
        "unwrap" => {
            let phases = calculus::unwrapped(x.data.iter().map(|v| v.re / turn));
            x.with(Data::Real(phases.into_iter().map(|v| v * turn).collect()))
        }
        _ => return None,
    };
    if !matches!(name, "db" | "ph" | "phase" | "cph" | "cphase" | "unwrap") {
        result.quantity = part_of(x.quantity);
    }
    Some(Ok(result))
}

fn statistics(name: &str, x: &Vector) -> Option<Vector> {
    let count = x.len() as f64;
    let sum: Complex64 = x.data.iter().sum();
    let single = |value: Complex64| match &x.data {
        Data::Real(_) => x.with(Data::Real(vec![value.re])),
        Data::Complex(_) => x.with(Data::Complex(vec![value])),
    };
    // Extremes are taken of the real and imaginary parts apart.
    let extreme = |pick: fn(f64, f64) -> f64| {
        let first = x.data.extended(0);
        single(x.data.iter().fold(first, |a, b| Complex64::new(pick(a.re, b.re), pick(a.im, b.im))))
    };
    Some(match name {
        "length" => x.with(Data::Real(vec![count])),
        "mean" => single(sum / count),
        "vecmin" | "minimum" => extreme(f64::min),
        "vecmax" | "maximum" => extreme(f64::max),
        "stddev" => {
            let mean = sum / count;
            let squares: f64 = x.data.iter().map(|v| (v - mean).norm_sqr()).sum();
            x.with(Data::Real(vec![(squares / (count - 1.0).max(1.0)).sqrt()]))
        }
        "avg" => {
            let mut total = Complex64::ZERO;
            let running = x.data.iter().enumerate().map(|(at, value)| {
                total += value;
                total / (at + 1) as f64
            });
            let running: Vec<Complex64> = running.collect();
            real_if(x, running)
        }
        "norm" => {
            let largest = x.data.iter().map(|v| v.norm()).fold(0.0, f64::max);
            let factor = if largest == 0.0 { 1.0 } else { 1.0 / largest };
            real_if(x, x.data.iter().map(|v| v * factor).collect())
        }
        "vecd" => {
            let last = x.len() - 1;
            let at = |index: usize| x.data.extended(index);
            let differences = (0..x.len()).map(|i| at((i + 1).min(last)) - at(i.max(1) - 1));
            real_if(x, differences.collect())
        }
        "m3avg" => {
            let last = x.len() - 1;
            let at = |index: usize| x.data.extended(index);
            let smooth = (0..x.len()).map(|i| {
                if i == 0 || i == last {
                    at(i)
                } else {
                    (at(i - 1) + at(i + 1)) / 4.0 + at(i) / 2.0
                }
            });
            real_if(x, smooth.collect())
        }
        "sortorder" => {
            let values = x.data.reals();
            let mut order: Vec<usize> = (0..values.len()).collect();
            order.sort_by(|&a, &b| values[a].total_cmp(&values[b]));
            x.with(Data::Real(order.into_iter().map(|at| at as f64).collect()))
        }
        _ => return None,
    })
}

/// Values that are real when those of `x` are.
fn real_if(x: &Vector, values: Vec<Complex64>) -> Vector {
    x.with(if x.data.is_complex() {
        Data::Complex(values)
    } else {
        Data::Real(values.into_iter().map(|value| value.re).collect())
    })
}

/// Longest vector that a script can ask for: a gigabyte of numbers.
const MAX_LENGTH: f64 = 1.34e8;

fn generators(name: &str, x: &Vector) -> Option<Outcome> {
    if !matches!(name, "vector" | "unitvec" | "cvector") {
        return None;
    }
    let size = x.data.extended(0).norm();
    if !(1.0..=MAX_LENGTH).contains(&size) {
        return Some(Err(format!("`{name}({size})` cannot be made: the length is not possible")));
    }
    let count = 0..size as usize;
    let data = match name {
        "vector" => Data::Real(count.map(|at| at as f64).collect()),
        "unitvec" => Data::Real(count.map(|_| 1.0).collect()),
        _ => Data::Complex(count.map(|at| (at as f64).into()).collect()),
    };
    Some(Ok(Vector { quantity: Quantity::Other, plot: None, dims: Vec::new(), ..x.with(data) }))
}

/// Random numbers, one for each value.
fn random(name: &str, x: &Vector, cx: &mut Context<'_>) -> Option<Vector> {
    let random = &mut cx.random;
    let mut draw = |value: f64| match name {
        // A whole number from 0 up to the value.
        "rnd" => (random.uniform() * value.floor().abs()).floor(),
        "sgauss" => random.gaussian(),
        "sunif" => 2.0 * random.uniform() - 1.0,
        "exponential" => -value * (1.0 - random.uniform()).ln(),
        // Knuth's method in logarithms, which does not underflow.
        _ => {
            let mut total = 0.0;
            let mut count = -1.0;
            while total <= value && count < 1e6 {
                total -= (1.0 - random.uniform()).ln();
                count += 1.0;
            }
            count
        }
    };
    if !matches!(name, "rnd" | "sgauss" | "sunif" | "exponential" | "poisson") {
        return None;
    }
    let values = x.data.reals().into_iter().map(&mut draw).collect();
    Some(x.with(Data::Real(values)))
}

/// Moves a vector of another plot to the scale of the current one.
fn interpolate(x: &Vector, cx: &Context<'_>) -> Outcome {
    let from = cx.scale(x)?;
    let to = cx.current_scale()?;
    let values = calculus::interpolated(&from, &x.data.reals(), &to);
    let mut result = x.with(Data::Real(values));
    (result.quantity, result.plot) = (x.quantity, Some(cx.plots.current_index()));
    Ok(result)
}
