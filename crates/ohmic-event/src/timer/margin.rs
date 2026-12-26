//! The ends of the integral of `int`.

use ohmic_base::Unknown;

use crate::law::dynamic::Ends;

/// Watches an integral on its way to an end.
#[derive(Clone, Debug)]
pub(crate) struct Margin {
    unknown: Unknown,
    ends: Ends,
    /// The integral at the last accepted time.
    last: f64,
}

impl Margin {
    pub(crate) const fn new(unknown: Unknown, ends: Ends) -> Self {
        Self { unknown, ends, last: 0.0 }
    }

    pub(super) fn inspect(&self, start: f64, time: f64, x: &[f64]) -> Option<f64> {
        let Ends { lower, upper, reach } = self.ends;
        let now = x[self.unknown.index()];
        let end = if now > upper + reach && self.last < upper - reach {
            upper
        } else if now < lower - reach && self.last > lower + reach {
            lower
        } else {
            return None;
        };
        Some(start + (end - self.last) / (now - self.last) * (time - start))
    }

    pub(super) fn begin(&mut self, x: &[f64]) {
        self.last = x[self.unknown.index()];
    }

    /// Returns whether the integral has reached an end that it was not at.
    pub(super) fn accept(&mut self, x: &[f64]) -> bool {
        let Ends { lower, upper, reach } = self.ends;
        let is_at_end = |value: f64| value >= upper - reach || value <= lower + reach;
        let before = std::mem::replace(&mut self.last, x[self.unknown.index()]);
        is_at_end(self.last) && !is_at_end(before)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_ends_where_the_integral_does() {
        let ends = Ends { lower: -1.0, upper: 2.0, reach: 0.125 };
        let mut margin = Margin::new(Unknown(1), ends);
        for (last, now, end) in [
            (0.0, 4.0, Some(15.0)),
            (0.0, 2.1, None),
            (1.9, 4.0, None),
            (0.0, -4.0, Some(12.5)),
            (4.0, 0.0, None),
        ] {
            margin.begin(&[0.0, last]);
            assert_eq!(margin.inspect(10.0, 20.0, &[0.0, now]), end);
        }
    }

    #[test]
    fn reaching_an_end_is_a_corner() {
        let ends = Ends { lower: -1.0, upper: 2.0, reach: 0.125 };
        let mut margin = Margin::new(Unknown(1), ends);
        margin.begin(&[0.0, 0.0]);
        for (now, is_corner) in
            [(1.8, false), (1.9, true), (2.0, false), (1.0, false), (-1.0, true), (-1.1, false)]
        {
            assert_eq!(margin.accept(&[0.0, now]), is_corner, "{now}");
        }
    }
}
