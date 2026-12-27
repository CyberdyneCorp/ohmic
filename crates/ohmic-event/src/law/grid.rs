//! `table2d` and `table3d`: values between the points of a grid.

use std::sync::Arc;

use ohmic_base::{SimResult, parse_number};

use crate::cell::{At, Law, Rows};
use crate::params::Reader;

/// Most values of one table.
const MOST_VALUES: usize = 1 << 22;
/// Most axes of a table.
const MOST_AXES: usize = 3;

/// Values at the points of a grid. The first axis changes fastest.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Grid {
    /// The positions along each axis, which rise.
    axes: Vec<Vec<f64>>,
    values: Vec<f64>,
}

/// Where an input lies on its axis.
#[derive(Clone, Copy, Debug, Default)]
struct Place {
    /// The point below, and the distance of the points of one step there.
    index: usize,
    stride: usize,
    /// The way to the next point as a share, and how fast the input changes it.
    share: f64,
    by_input: f64,
}

impl Grid {
    /// Reads the size of each axis, then the positions along each axis, then the
    /// values. Lines that start with `*` are comments.
    pub(crate) fn parse(text: &str, axes: usize) -> Result<Self, String> {
        let lines = text.lines().map(str::trim_start).filter(|line| !line.starts_with('*'));
        let mut words = lines.flat_map(str::split_whitespace);
        let mut next = |what: &str| {
            let word = words.next().ok_or_else(|| format!("it ends before {what}"))?;
            let number = parse_number(word).filter(|number| number.is_finite());
            number.ok_or_else(|| format!("`{word}` is not a number for {what}"))
        };
        let mut sizes = Vec::with_capacity(axes);
        let mut count: usize = 1;
        for axis in 0..axes {
            let size = next(&format!("the size of axis {}", axis + 1))?;
            if size.fract() != 0.0 || !(2.0..=MOST_VALUES as f64).contains(&size) {
                return Err(format!("an axis has 2 to {MOST_VALUES} points, not {size}"));
            }
            sizes.push(size as usize);
            count = count.saturating_mul(size as usize);
        }
        if count > MOST_VALUES {
            return Err(format!("a table has up to {MOST_VALUES} values, not {count}"));
        }
        let mut positions = Vec::with_capacity(axes);
        for (axis, size) in sizes.iter().enumerate() {
            let name = format!("the positions along axis {}", axis + 1);
            let axis: Vec<f64> = (0..*size).map(|_| next(&name)).collect::<Result<_, _>>()?;
            if axis.windows(2).any(|pair| pair[1] <= pair[0]) {
                return Err(format!("{name} must rise"));
            }
            positions.push(axis);
        }
        let mut values = Vec::new();
        for _ in 0..count {
            values.push(next("the last value")?);
        }
        if words.next().is_some() {
            return Err(format!("it has more than {count} values"));
        }
        Ok(Self { axes: positions, values })
    }

    /// The value at `inputs`, straight between the points along each axis.
    /// Outside the table it is that of the nearest place inside. Writes the
    /// derivatives of exactly this function to `slopes`.
    fn at(&self, inputs: &[f64], slopes: &mut [f64; MOST_AXES]) -> f64 {
        let mut places = [Place::default(); MOST_AXES];
        let mut stride = 1;
        for ((place, axis), &input) in places.iter_mut().zip(&self.axes).zip(inputs) {
            let above = axis.partition_point(|&position| position <= input);
            let index = above.clamp(1, axis.len() - 1) - 1;
            let length = axis[index + 1] - axis[index];
            let is_inside = input >= axis[0] && input <= axis[axis.len() - 1];
            *place = Place {
                index,
                stride,
                share: ((input - axis[index]) / length).clamp(0.0, 1.0),
                by_input: if is_inside { 1.0 / length } else { 0.0 },
            };
            stride *= axis.len();
        }
        let places = &places[..self.axes.len()];
        let mut value = 0.0;
        // Each bit of `corner` chooses an end of the step along one axis.
        for corner in 0..1_usize << places.len() {
            let is_upper = |axis: usize| corner >> axis & 1 == 1;
            let mut index = 0;
            for (axis, place) in places.iter().enumerate() {
                index += (place.index + usize::from(is_upper(axis))) * place.stride;
            }
            let weight = |(axis, place): (usize, &Place)| {
                if is_upper(axis) { place.share } else { 1.0 - place.share }
            };
            let here = self.values[index];
            value += here * places.iter().enumerate().map(weight).product::<f64>();
            for (axis, place) in places.iter().enumerate() {
                let others = places.iter().enumerate().filter(|(other, _)| *other != axis);
                let sign = if is_upper(axis) { 1.0 } else { -1.0 };
                slopes[axis] += sign * here * place.by_input * others.map(weight).product::<f64>();
            }
        }
        value
    }
}

/// `offset + gain * table`, whose columns are the inputs.
#[derive(Clone, Debug)]
pub(crate) struct Lookup {
    grid: Arc<Grid>,
    offset: f64,
    gain: f64,
}

impl Lookup {
    pub(crate) fn read(reader: &mut Reader<'_>, grid: Arc<Grid>) -> SimResult<Self> {
        // They shape the derivatives of ngspice and its messages.
        reader.ignore(&["order", "verbose"]);
        let (offset, gain) = (reader.number("offset", 0.0)?, reader.number("gain", 1.0)?);
        Ok(Self { grid, offset, gain })
    }
}

impl Law for Lookup {
    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        let mut slopes = [0.0; MOST_AXES];
        out.value(0, self.offset + self.gain * self.grid.at(at.columns, &mut slopes));
        for (column, slope) in slopes.iter().take(at.columns.len()).enumerate() {
            out.slope(0, column, self.gain * slope);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::check::Bench;

    const FLAT: &str = "* two axes\n3\n2\n* x\n0 1 3\n * y\n-1 1\n* values\n1 2 4\n5 6 1\n";

    fn law(text: &str, axes: usize) -> Lookup {
        let grid = Arc::new(Grid::parse(text, axes).unwrap());
        Lookup { grid, offset: 0.5, gain: 2.0 }
    }

    #[test]
    fn values_lie_between_the_points() {
        let law = law(FLAT, 2);
        let bench = Bench::default();
        for (x, y, expected) in [
            (0.0, -1.0, 1.0),
            (3.0, 1.0, 1.0),
            (1.0, 0.0, 4.0),
            (2.0, 0.0, 3.25),
            (-4.0, -7.0, 1.0),
            (9.0, 0.0, 2.5),
        ] {
            let found = bench.eval(&law, 1, &[x, y]);
            assert_eq!(found.values[0], 0.5 + 2.0 * expected, "{x} {y}");
        }
        for (x, y) in [(0.3, -0.5), (2.9, 0.9), (1.5, 0.0), (-1.0, 0.2), (0.5, 4.0)] {
            bench.assert_slopes(&law, 1, &[x, y], 1e-4);
        }
    }

    #[test]
    fn a_third_axis_changes_slowest() {
        let law = law("2 2 2\n0 1\n0 1\n0 1\n0 1 10 11\n100 101 110 111", 3);
        let bench = Bench::default();
        let found = bench.eval(&law, 1, &[0.25, 0.5, 0.75]);
        assert_eq!(found.values[0], 0.5 + 2.0 * (0.25 + 5.0 + 75.0));
        assert_eq!(found.slopes[..3], [2.0, 20.0, 200.0]);
    }

    #[test]
    fn mistakes_are_named() {
        for (text, reason) in [
            ("", "it ends before the size of axis 1"),
            ("1 2", "an axis has 2 to 4194304 points, not 1"),
            ("2.5 2", "an axis has 2 to 4194304 points, not 2.5"),
            ("4000 4000", "a table has up to 4194304 values, not 16000000"),
            ("2 2 0 0 0 1", "the positions along axis 1 must rise"),
            ("2 2 0 1 0 b", "`b` is not a number for the positions along axis 2"),
            ("2 2 0 1 0 1 1 2 3", "it ends before the last value"),
            ("2 2 0 1 0 1 1 2 3 4 5", "it has more than 4 values"),
        ] {
            assert_eq!(Grid::parse(text, 2).unwrap_err(), reason, "{text}");
        }
    }
}
