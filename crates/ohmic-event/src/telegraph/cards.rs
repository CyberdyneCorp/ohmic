//! Reads the models of transmission lines.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;

use super::LineInstance;
use super::growth::{self, Growth, USUAL_CUTOFF};
use super::law::Telegraph;
use super::matrix::Matrix;
use super::modes::{Relaxations, Totals};
use crate::params::Reader;

/// Parameters of `ltra` that steer the algorithms of ngspice.
const STEERING: [&str; 15] = [
    "rel",
    "abs",
    "steplimit",
    "nosteplimit",
    "nocontrol",
    "control",
    "lininterp",
    "quadinterp",
    "mixedinterp",
    "truncnr",
    "truncdontcut",
    "compactrel",
    "compactabs",
    "ltra",
    "level",
];

/// The length of a line: that of the element, or that of its model.
fn length(reader: &mut Reader<'_>, name: &'static str, own: Option<f64>) -> SimResult<f64> {
    let (length, name) = match own {
        Some(length) => {
            // The model may have one, too.
            reader.optional(name)?;
            (length, "len")
        }
        None => (reader.required(name)?, name),
    };
    if length > 0.0 && length.is_finite() {
        return Ok(length);
    }
    reader.error(format!("`{name}` is {length}, but it must be greater than zero"))
}

/// The least and the largest `fgd`, far from what numbers can hold.
const CUTOFFS: [f64; 2] = [1e-30, 1e30];
/// This share of the capacitance must be left at the highest frequencies, or
/// rounding decides how large it is.
const LEAST_CAPACITANCE: f64 = 1e-6;

/// `fgd`, where zero stands for none.
fn cutoff(reader: &mut Reader<'_>) -> SimResult<f64> {
    match reader.number("fgd", 0.0)? {
        0.0 => Ok(USUAL_CUTOFF),
        value if value < 0.0 => {
            reader.error(format!("`fgd` is {value}, but it must not be negative"))
        }
        value if (CUTOFFS[0]..=CUTOFFS[1]).contains(&value) => Ok(value),
        value => {
            let [least, most] = CUTOFFS;
            reader.error(format!(
                "`fgd` is {value:e}, but it must be zero or between {least:e} and {most:e}"
            ))
        }
    }
}

/// The capacitance that is left at the highest frequencies must be positive.
fn too_lossy<T>(reader: &Reader<'_>) -> SimResult<T> {
    reader.error(
        "`gd` is too large for `c`: a dielectric that loses so much power would need more \
         capacitance than `c` at 1 GHz",
    )
}

/// Reads an `ltra` or `txl` card. The second value is the length.
pub(super) fn single(
    instance: &LineInstance,
    card: &ModelCard,
) -> SimResult<(Telegraph, f64, Vec<String>)> {
    let mut reader = Reader::new(&instance.name, card);
    let is_ltra = card.kind == "ltra";
    let length = length(&mut reader, if is_ltra { "len" } else { "length" }, instance.length)?;
    let mut total = |name| match reader.number(name, 0.0)? {
        value if value >= 0.0 => Ok(value * length),
        value => reader.error(format!("`{name}` is {value}, but it must not be negative")),
    };
    let nominal = Telegraph {
        resistance: total("r")?,
        inductance: total("l")?,
        conductance: total("g")?,
        capacitance: total("c")?,
        // `ltra` has no such losses in ngspice, and says so in its manual.
        growth: if is_ltra {
            Growth::NONE
        } else {
            Growth::new(total("rs")?, total("gd")?, cutoff(&mut reader)?)
        },
    };
    if !nominal.is_supported() {
        if !nominal.growth.is_none() {
            return reader.error("a line with `rs` or `gd` needs `l` and `c`");
        }
        return reader.error(
            "a line needs `c` with `l`, `r` or both, or `r` and `g` alone. `g` can join any of \
             these",
        );
    }
    let law = Telegraph::from_nominal(&nominal);
    if nominal.growth.leak > 0.0 && law.capacitance <= LEAST_CAPACITANCE * nominal.capacitance {
        return too_lossy(&reader);
    }
    if is_ltra {
        reader.ignore(&STEERING);
    }
    Ok((law, length, reader.finish()?))
}

/// Reads a `cpl` card. The second value is the length.
pub(super) fn coupled(
    instance: &LineInstance,
    card: &ModelCard,
) -> SimResult<(Totals, f64, Vec<String>)> {
    let mut reader = Reader::new(&instance.name, card);
    let size = instance.nodes.len() / 2 - 1;
    let length = length(&mut reader, "length", instance.length)?;
    let mut total = |name| triangle(&mut reader, name, size).map(|matrix| matrix.scaled(length));
    let [resistance, inductance, conductance, nominal, skin, leak] =
        [total("r")?, total("l")?, total("g")?, total("c")?, total("rs")?, total("gd")?];
    warn_of_sign(&mut reader, "c", "capacitance", &nominal);
    warn_of_sign(&mut reader, "g", "conductance", &conductance);
    warn_of_sign(&mut reader, "gd", "conductance", &leak);
    let cutoff = cutoff(&mut reader)?;
    let mut capacitance = nominal.clone();
    if !(skin.is_zero() && leak.is_zero()) {
        if inductance.is_zero() {
            return reader.error("a line with `rs` or `gd` needs `l` and `c`");
        }
        capacitance = nominal.plus(-growth::storage(cutoff), &leak);
        let least = capacitance.plus(-LEAST_CAPACITANCE, &nominal);
        if nominal.root().is_some() && least.root().is_none() {
            return too_lossy(&reader);
        }
    }
    let relaxations = Relaxations::default();
    let totals = Totals {
        resistance,
        inductance,
        conductance,
        capacitance,
        skin,
        leak,
        cutoff,
        relaxations,
    };
    Ok((totals, length, reader.finish()?))
}

/// Tells of the usual mistake in matrices whose numbers beside the diagonal
/// belong to a part between two conductors.
fn warn_of_sign(reader: &mut Reader<'_>, name: &str, what: &str, matrix: &Matrix<f64>) {
    let size = matrix.size();
    let mut pairs = (0..size).flat_map(|i| (i + 1..size).map(move |j| (i, j)));
    if let Some((i, j)) = pairs.find(|&(i, j)| matrix.at(i, j) > 0.0) {
        reader.warn(&format!(
            "`{name}` is positive between the conductors {} and {}, but in this matrix the {what} \
             between two conductors counts as negative",
            i + 1,
            j + 1
        ));
    }
}

/// Reads a symmetric matrix from its upper triangle, row by row. It is zero if it
/// is not given.
fn triangle(reader: &mut Reader<'_>, name: &'static str, size: usize) -> SimResult<Matrix<f64>> {
    let values = reader.list(name)?;
    let expected = size * (size + 1) / 2;
    if values.is_empty() {
        return Ok(Matrix::new(size, |_, _| 0.0));
    }
    if values.len() != expected {
        return reader.error(format!(
            "`{name}` has {} values, but {size} conductors need {expected}: the matrix from its \
             diagonal to the right, row by row",
            values.len()
        ));
    }
    Ok(Matrix::new(size, |i, j| {
        let (row, column) = (i.min(j), i.max(j));
        values[row * size - row * (row + 1) / 2 + column]
    }))
}
