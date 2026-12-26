//! The response of a source over frequency, given as a table.

use std::f64::consts::TAU;

use num_complex::Complex64;

/// What the second and third number of a row of a table are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResponseFormat {
    /// Magnitude and phase.
    Polar {
        /// Whether the magnitude is in decibels.
        decibels: bool,
        /// Whether the phase is in degrees and not in radians.
        degrees: bool,
    },
    /// Real and imaginary part.
    Rectangular,
}

/// One row of a table.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Point {
    frequency: f64,
    magnitude: f64,
    /// In radians, without jumps from row to row.
    phase: f64,
}

/// A response over frequency.
///
/// By the manuals of `PSpice` and HSPICE the decibels follow a straight line over the
/// logarithm of the frequency, and the phase one over the frequency. From a row
/// at 0 Hz or without magnitude, where there are no logarithms, the magnitude
/// follows a straight line over the frequency. Outside the table it is zero.
#[derive(Clone, Debug, PartialEq)]
pub struct FrequencyTable {
    points: Vec<Point>,
    delay: f64,
}

impl FrequencyTable {
    /// Reads rows of three numbers, the first of which is a frequency in hertz.
    /// `delay` is added to the response. Fails with what is wrong.
    pub fn new(rows: &[[f64; 3]], format: ResponseFormat, delay: f64) -> Result<Self, String> {
        let mut points: Vec<Point> = Vec::with_capacity(rows.len());
        for &[frequency, a, b] in rows {
            let last = points.last();
            if !(frequency >= 0.0 && last.is_none_or(|last| frequency > last.frequency)) {
                return Err(format!(
                    "the frequencies of a table must rise and not be negative, unlike {frequency}"
                ));
            }
            let (magnitude, phase) = match format {
                ResponseFormat::Rectangular => {
                    let turn = b.atan2(a);
                    // The same angle, next to that of the row before.
                    let before = last.map_or(turn, |last| last.phase);
                    (a.hypot(b), turn + TAU * ((before - turn) / TAU).round())
                }
                ResponseFormat::Polar { decibels, degrees } => (
                    if decibels { 10.0_f64.powf(a / 20.0) } else { a },
                    if degrees { b.to_radians() } else { b },
                ),
            };
            if !(magnitude >= 0.0 && magnitude.is_finite() && phase.is_finite()) {
                return Err(format!("the magnitude at {frequency} Hz is not possible"));
            }
            points.push(Point { frequency, magnitude, phase });
        }
        if points.is_empty() {
            return Err("a table over frequency needs at least one row".to_owned());
        }
        if !delay.is_finite() {
            return Err("the delay of a table must be a number".to_owned());
        }
        Ok(Self { points, delay })
    }

    /// The response times a number.
    #[must_use]
    pub fn scaled(mut self, factor: f64) -> Self {
        let turn = if factor < 0.0 { std::f64::consts::PI } else { 0.0 };
        for point in &mut self.points {
            point.magnitude *= factor.abs();
            point.phase += turn;
        }
        self
    }

    /// The response at `frequency` in hertz. At 0 Hz it is real.
    #[must_use]
    pub fn at(&self, frequency: f64) -> Complex64 {
        let above = self.points.partition_point(|point| point.frequency < frequency);
        let Some(high) = self.points.get(above) else { return Complex64::ZERO };
        let (magnitude, phase) = if high.frequency == frequency {
            (high.magnitude, high.phase)
        } else if above == 0 {
            return Complex64::ZERO;
        } else {
            between(&self.points[above - 1], high, frequency)
        };
        let response = Complex64::from_polar(magnitude, phase - TAU * frequency * self.delay);
        if frequency == 0.0 { response.re.into() } else { response }
    }
}

/// Magnitude and phase at a frequency between two rows.
fn between(low: &Point, high: &Point, frequency: f64) -> (f64, f64) {
    let share = (frequency - low.frequency) / (high.frequency - low.frequency);
    let phase = low.phase + share * (high.phase - low.phase);
    let magnitude = if low.frequency > 0.0 && low.magnitude > 0.0 && high.magnitude > 0.0 {
        let share = (frequency / low.frequency).ln() / (high.frequency / low.frequency).ln();
        low.magnitude * (high.magnitude / low.magnitude).powf(share)
    } else {
        low.magnitude + share * (high.magnitude - low.magnitude)
    };
    (magnitude, phase)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

    use super::*;

    const DECIBELS: ResponseFormat = ResponseFormat::Polar { decibels: true, degrees: true };

    #[track_caller]
    fn close(found: Complex64, expected: Complex64) {
        assert!((found - expected).norm() < 1e-12, "{found}, not {expected}");
    }

    #[test]
    fn values_between_rows_follow_the_manuals() {
        let rows = [[1e3, 0.0, 0.0], [1e5, -40.0, -99.0]];
        let table = FrequencyTable::new(&rows, DECIBELS, 0.0).unwrap();
        close(table.at(1e3), 1.0.into());
        // Half of the decibels at the geometric mean, but 1/11 of the phase.
        close(table.at(1e4), Complex64::from_polar(0.1, -9.0_f64.to_radians()));
        close(table.at(1e5), Complex64::from_polar(0.01, -99.0_f64.to_radians()));
        assert_eq!(table.at(999.0), Complex64::ZERO);
        assert_eq!(table.at(100_001.0), Complex64::ZERO);
        assert_eq!(table.at(0.0), Complex64::ZERO);
    }

    #[test]
    fn a_row_at_zero_has_a_straight_line() {
        let polar = ResponseFormat::Polar { decibels: false, degrees: false };
        let table = FrequencyTable::new(&[[0.0, 2.0, 0.0], [10.0, 0.0, 1.0]], polar, 0.0).unwrap();
        assert_eq!(table.at(0.0), 2.0.into());
        close(table.at(5.0), Complex64::from_polar(1.0, 0.5));
    }

    #[test]
    fn angles_take_the_short_way_and_a_delay_turns_them() {
        // 170 and 190 degrees, that is -170.
        let angle = 170.0_f64.to_radians();
        let rows = [[1.0, angle.cos(), angle.sin()], [3.0, angle.cos(), -angle.sin()]];
        let table = FrequencyTable::new(&rows, ResponseFormat::Rectangular, 0.0).unwrap();
        close(table.at(2.0), (-1.0).into());
        let late = FrequencyTable::new(&rows, ResponseFormat::Rectangular, 0.125).unwrap();
        close(late.at(2.0), Complex64::I);
    }

    #[test]
    fn impossible_tables_are_refused() {
        for rows in [&[][..], &[[2.0, 0.0, 0.0], [1.0, 0.0, 0.0]], &[[-1.0, 0.0, 0.0]]] {
            assert!(FrequencyTable::new(rows, DECIBELS, 0.0).is_err(), "{rows:?}");
        }
        let polar = ResponseFormat::Polar { decibels: false, degrees: true };
        assert!(FrequencyTable::new(&[[1.0, -1.0, 0.0]], polar, 0.0).is_err());
    }
}
