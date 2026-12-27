//! Models whose output depends on what happened before.

use ohmic_base::SimResult;

use crate::cell::{At, Law, Rows};
use crate::params::Reader;
use crate::smooth::{Corners, Curve};

/// `hyst`, and the magnetic `core` in its second mode: a line with a flat part on
/// either side, further to the right for a rising input than for a falling one.
///
/// It remembers which of the two curves applies: 1 for the one of a falling
/// input. That changes only beyond the ends, where both agree.
#[derive(Clone, Debug)]
pub(crate) struct Hysteresis {
    /// The curve in the middle of the two.
    curve: Curve,
    /// Distance to either of them.
    shift: f64,
    /// Beyond them both are flat.
    ends: [f64; 2],
}

impl Hysteresis {
    pub(crate) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        let (low, high) = (reader.number("in_low", 0.0)?, reader.number("in_high", 1.0)?);
        if high <= low {
            return reader.error(format!("`in_high`, {high}, must be above `in_low`, {low}"));
        }
        let shift = reader.number("hyst", 0.1)?;
        if shift < 0.0 {
            return reader.error(format!("`hyst` is {shift}, but it must not be negative"));
        }
        let outputs =
            [reader.number("out_lower_limit", 0.0)?, reader.number("out_upper_limit", 1.0)?];
        let corners = Corners::read(reader)?;
        let margin = shift + corners.width(high - low);
        Ok(Self {
            curve: Curve::new(&[low, high], &outputs, corners, true),
            shift,
            ends: [low - margin, high + margin],
        })
    }
}

impl Law for Hysteresis {
    fn memory(&self) -> usize {
        1
    }

    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        let input = at.columns[0];
        // Within a time step the input may go back and forth while the solver
        // iterates, so only the last accepted point counts.
        let before = at.accepted(0).or_else(|| at.recall(0)).unwrap_or(0.0);
        let falls = if input >= self.ends[1] {
            1.0
        } else if input <= self.ends[0] {
            0.0
        } else {
            before
        };
        out.save(0, falls);
        let shift = if falls > 0.5 { self.shift } else { -self.shift };
        let (value, slope) = self.curve.at(input + shift);
        out.value(0, value);
        out.slope(0, 0, slope);
    }
}

/// `astate`: the input some time steps ago, which the event side remembers. At
/// rest, and for small signals, there are no steps and the output is the input.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Earlier;

impl Law for Earlier {
    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        if at.is_rest() {
            out.value(0, at.columns[0]);
            out.slope(0, 0, 1.0);
        } else {
            out.value(0, at.drive(0));
        }
    }
}

/// `slew`: follows the input no faster than two slopes allow. It remembers its
/// output and the time.
#[derive(Clone, Debug)]
pub(crate) struct Slew {
    pub(crate) rise: f64,
    pub(crate) fall: f64,
}

impl Slew {
    pub(crate) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        let (rise, fall) =
            (reader.positive("rise_slope", 1e-9)?, reader.positive("fall_slope", 1e-9)?);
        Ok(Self { rise, fall })
    }
}

impl Law for Slew {
    fn memory(&self) -> usize {
        2
    }

    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        let input = at.columns[0];
        let before = at.accepted(0).zip(at.accepted(1)).filter(|_| !at.is_rest());
        let output = before.map_or(input, |(output, time)| {
            let step = (at.cx.time - time).max(0.0);
            input.clamp(output - self.fall * step, output + self.rise * step)
        });
        out.save(0, output);
        out.save(1, at.cx.time);
        out.value(0, output);
        out.slope(0, 0, if output == input { 1.0 } else { 0.0 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::check::Bench;
    use crate::params::test_card;

    /// The values are those of ngspice 47.
    #[test]
    fn a_curve_applies_until_the_other_end() {
        let values = [("hyst", 0.25), ("out_upper_limit", 4.0), ("input_domain", 0.2)];
        let card = test_card("hyst", &values);
        let law = Hysteresis::read(&mut Reader::new("a", &card)).unwrap();
        let mut bench = Bench { state: vec![0.0], ..Bench::default() };
        for (input, expected) in [
            (0.1, 0.0125),
            (0.8, 2.2),
            (0.5, 1.0),
            (1.1, 3.3875),
            (2.0, 4.0),
            (0.8, 3.8875),
            (0.5, 3.0),
            (1.1, 4.0),
            (-0.3, 0.1125),
            (-1.0, 0.0),
            (0.5, 1.0),
        ] {
            let found = bench.eval(&law, 1, &[input]);
            assert!((found.values[0] - expected).abs() < 1e-12, "{input}: {found:?}");
            bench.assert_slopes(&law, 1, &[input], 1e-6);
            bench.state[0] = found.saved[0].unwrap();
        }
    }

    #[test]
    fn a_follower_has_two_speeds() {
        let law = Slew { rise: 2.0, fall: 1.0 };
        let bench = Bench {
            state: vec![0.0; 2],
            accepted: Some(vec![5.0, 10.0]),
            time: 10.5,
            ..Bench::default()
        };
        for (input, expected) in [(9.0, 6.0), (5.8, 5.8), (4.7, 4.7), (0.0, 4.5)] {
            let found = bench.eval(&law, 1, &[input]);
            assert_eq!(found.values[0], expected);
            assert_eq!(found.saved, [Some(expected), Some(10.5)]);
            bench.assert_slopes(&law, 1, &[input], 1e-6);
        }
        assert_eq!(
            Bench { state: vec![0.0; 2], ..Bench::default() }.eval(&law, 1, &[9.0]).values[0],
            9.0
        );
    }
}
