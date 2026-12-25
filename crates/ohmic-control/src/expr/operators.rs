//! Operators between vectors, element by element.

use num_complex::Complex64;
use ohmic_results::Quantity;

use super::parse::Operator;
use crate::value::{Data, Vector};

/// Applies `operator`. The shorter vector is extended with its last value.
pub(super) fn binary(operator: Operator, a: &Vector, b: &Vector) -> Result<Vector, String> {
    if a.len() == 0 || b.len() == 0 {
        return Err("a vector without values cannot be used here".to_owned());
    }
    let length = a.len().max(b.len());
    let data = match (&a.data, &b.data, operator) {
        (_, _, Operator::Pair) => Data::Complex(
            (0..length)
                .map(|at| a.data.extended(at) + Complex64::I * b.data.extended(at))
                .collect(),
        ),
        (Data::Real(x), Data::Real(y), _) => {
            let last = |values: &[f64], at: usize| values[at.min(values.len() - 1)];
            let each = (0..length).map(|at| real(operator, last(x, at), last(y, at)));
            Data::Real(each.collect::<Result<_, _>>()?)
        }
        _ => complex(operator, &a.data, &b.data, length)?,
    };
    let longest = if b.len() > a.len() { b } else { a };
    let mut result = longest.with(data);
    result.plot = a.plot.or(b.plot);
    if matches!(operator, Operator::Add | Operator::Subtract) && a.quantity == b.quantity {
        result.quantity = a.quantity;
    }
    Ok(result)
}

fn truth(value: bool) -> f64 {
    if value { 1.0 } else { 0.0 }
}

fn undefined(what: &str) -> String {
    format!("{what} is not defined")
}

fn real(operator: Operator, a: f64, b: f64) -> Result<f64, String> {
    Ok(match operator {
        Operator::Add => a + b,
        Operator::Subtract => a - b,
        Operator::Multiply => a * b,
        Operator::Divide if b == 0.0 => return Err(undefined("a division by zero")),
        Operator::Divide => a / b,
        Operator::Modulo => modulo(a, b)?,
        Operator::Power if a < 0.0 && b.fract() != 0.0 => {
            return Err(undefined("a fractional power of a negative number"));
        }
        Operator::Power => a.powf(b),
        Operator::Equal => truth(a == b),
        Operator::NotEqual => truth(a != b),
        Operator::Less => truth(a < b),
        Operator::LessEqual => truth(a <= b),
        Operator::Greater => truth(a > b),
        Operator::GreaterEqual => truth(a >= b),
        Operator::And => truth(a != 0.0 && b != 0.0),
        Operator::Or => truth(a != 0.0 || b != 0.0),
        Operator::Pair => return Err("expected a complex result".to_owned()),
    })
}

/// The remainder of whole numbers, which has the sign of the divisor.
fn modulo(a: f64, b: f64) -> Result<f64, String> {
    let (a, b) = (a.floor(), b.floor());
    if b == 0.0 {
        return Err(undefined("a remainder of a division by zero"));
    }
    Ok(a - b * (a / b).floor())
}

fn complex(operator: Operator, a: &Data, b: &Data, length: usize) -> Result<Data, String> {
    let pairs = (0..length).map(|at| (a.extended(at), b.extended(at)));
    let arithmetic = |each: fn(Complex64, Complex64) -> Result<Complex64, String>| {
        pairs.clone().map(|(a, b)| each(a, b)).collect::<Result<_, _>>().map(Data::Complex)
    };
    match operator {
        Operator::Add => arithmetic(|a, b| Ok(a + b)),
        Operator::Subtract => arithmetic(|a, b| Ok(a - b)),
        Operator::Multiply => arithmetic(|a, b| Ok(a * b)),
        Operator::Divide => arithmetic(|a, b| {
            if b.norm_sqr() == 0.0 { Err(undefined("a division by zero")) } else { Ok(a / b) }
        }),
        Operator::Power => arithmetic(|a, b| {
            if a.norm_sqr() == 0.0 {
                return Ok(if b.norm_sqr() == 0.0 { 1.0 } else { 0.0 }.into());
            }
            Ok(a.powc(b))
        }),
        Operator::Modulo => {
            arithmetic(|a, b| Ok(Complex64::new(modulo(a.re, b.re)?, modulo(a.im, b.im)?)))
        }
        // An order needs both parts to be in it, as in ngspice.
        _ => {
            let compare = |(a, b): (Complex64, Complex64)| match operator {
                Operator::And => Ok(truth(a.norm() != 0.0 && b.norm() != 0.0)),
                Operator::Or => Ok(truth(a.norm() != 0.0 || b.norm() != 0.0)),
                Operator::NotEqual => Ok(truth(a != b)),
                _ => Ok(real(operator, a.re, b.re)? * real(operator, a.im, b.im)?),
            };
            pairs.clone().map(compare).collect::<Result<_, String>>().map(Data::Real)
        }
    }
}

pub(super) fn negate(a: &Vector) -> Vector {
    let data = match &a.data {
        Data::Real(values) => Data::Real(values.iter().map(|value| -value).collect()),
        Data::Complex(values) => Data::Complex(values.iter().map(|value| -value).collect()),
    };
    Vector { quantity: a.quantity, ..a.with(data) }
}

pub(super) fn not(a: &Vector) -> Vector {
    let zero = |value: Complex64| truth(value.re == 0.0 && value.im == 0.0);
    a.with(Data::Real(a.data.iter().map(zero).collect()))
}

/// `a[index]`: one value, or one row when the vector has several dimensions.
pub(super) fn index(
    a: &Vector,
    index: &Vector,
    warnings: &mut Vec<String>,
) -> Result<Vector, String> {
    let at = whole(index)?;
    let (outer, inner) = match &a.dims[..] {
        [outer, rest @ ..] if !rest.is_empty() => (*outer, a.len() / outer.max(&1)),
        _ => (a.len(), 1),
    };
    let at = inside(at, outer, &a.name, warnings);
    let mut result = a.with(a.data.pick(at * inner..(at + 1) * inner));
    result.quantity = a.quantity;
    result.dims = if a.dims.len() > 2 { a.dims[1..].to_vec() } else { Vec::new() };
    Ok(result)
}

/// `a[from,to]`, backwards when `from` is the larger one.
pub(super) fn range(
    a: &Vector,
    from: &Vector,
    to: &Vector,
    warnings: &mut Vec<String>,
) -> Result<Vector, String> {
    let from = inside(whole(from)?, a.len(), &a.name, warnings);
    let to = inside(whole(to)?, a.len(), &a.name, warnings);
    let data =
        if from <= to { a.data.pick(from..to + 1) } else { a.data.pick((to..from + 1).rev()) };
    Ok(Vector { quantity: a.quantity, dims: Vec::new(), ..a.with(data) })
}

/// `a[[from,to]]`: the values where `scale` lies between two bounds.
pub(super) fn between(
    a: &Vector,
    scale: &[f64],
    from: &Vector,
    to: Option<&Vector>,
) -> Result<Vector, String> {
    let bound = |value: &Vector| value.scalar().ok_or("a bound must be one number".to_owned());
    let from = bound(from)?;
    let to = to.map_or(Ok(from), bound)?;
    let (low, high) = (from.min(to), from.max(to));
    let inside = |at: &usize| scale.get(*at).is_some_and(|x| (low..=high).contains(x));
    let data = a.data.pick((0..a.len()).filter(inside));
    if data.len() == 0 {
        return Err(format!("no value lies between {low} and {high}"));
    }
    Ok(Vector { quantity: a.quantity, dims: Vec::new(), ..a.with(data) })
}

fn whole(index: &Vector) -> Result<f64, String> {
    let value = index.scalar().filter(|value| value.is_finite());
    value.map(|value| (value + 0.5).floor()).ok_or("an index must be one number".to_owned())
}

/// The nearest index that exists, as in ngspice, with a warning when it is not
/// the one asked for.
fn inside(at: f64, length: usize, name: &str, warnings: &mut Vec<String>) -> usize {
    let nearest = at.clamp(0.0, length.saturating_sub(1) as f64);
    if nearest != at {
        let name = if name.is_empty() { "a vector" } else { name };
        warnings.push(format!("{name} has {length} values, so [{at}] is read as [{nearest}]"));
    }
    nearest as usize
}

/// Keeps the unit of a voltage or current when only a part of it is taken.
pub(super) const fn part_of(quantity: Quantity) -> Quantity {
    match quantity {
        Quantity::Voltage | Quantity::Current => quantity,
        _ => Quantity::Other,
    }
}
