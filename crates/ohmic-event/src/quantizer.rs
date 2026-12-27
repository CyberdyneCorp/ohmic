//! `adc_bridge` with one input and several outputs: a converter to a binary
//! number.

use crate::logic::Level;

/// Most bits of one converter.
pub(crate) const MOST_BITS: usize = 32;
/// Changes of a bit within one step that are listed. The engine ends the step at
/// the first of them wherever it can.
const MOST_CHANGES: u64 = 64;

/// One bit of the number. All of them share an input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bit {
    /// The input at which the number starts, and the one at which it would be
    /// one more than the largest. The first may be the greater one.
    pub(crate) low: f64,
    pub(crate) high: f64,
    pub(crate) bits: usize,
    /// The place of this bit, from zero for the one that counts least.
    pub(crate) place: usize,
}

impl Bit {
    /// Between two changes of this bit the input moves so far, in shares of the
    /// range.
    fn width(&self) -> f64 {
        (1_u64 << self.place) as f64 / (1_u64 << self.bits) as f64
    }

    /// How often the bit has changed since zero.
    fn count(&self, value: f64) -> u64 {
        let last = (1_u64 << (self.bits - self.place)) - 1;
        let share = (value - self.low) / (self.high - self.low);
        // The conversion raises a negative number to zero.
        ((share / self.width()).floor() as u64).min(last)
    }

    const fn level(count: u64) -> Level {
        if count % 2 == 1 { Level::One } else { Level::Zero }
    }

    pub(crate) fn classify(&self, value: f64) -> Level {
        Self::level(self.count(value))
    }

    /// The levels on the way from `start` to `value`, each with the input at
    /// which it begins.
    pub(crate) fn passes(&self, start: f64, value: f64) -> Vec<(f64, Level)> {
        let (from, to) = (self.count(start), self.count(value));
        let threshold =
            |count: u64| self.low + count as f64 * self.width() * (self.high - self.low);
        // On the way down a level begins where the next one ends.
        let pass =
            |count: u64| (threshold(if to > from { count } else { count + 1 }), Self::level(count));
        let changes = from.abs_diff(to);
        let listed = (1..=changes.min(MOST_CHANGES)).map(|step| {
            // The last one is always there.
            let step = if step == MOST_CHANGES { changes } else { step };
            pass(if to > from { from + step } else { from - step })
        });
        listed.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn bit(low: f64, high: f64, place: usize) -> Bit {
        Bit { low, high, bits: 3, place }
    }

    #[test]
    fn numbers_cover_the_range() {
        for (value, expected) in
            [(-5.0, 0), (0.0, 0), (0.125, 1), (0.5, 4), (0.87, 6), (0.875, 7), (9.0, 7)]
        {
            let number = |low: f64, high: f64| {
                let bits = (0..3).map(|place| bit(low, high, place).classify(value));
                bits.rev().fold(0, |number, level| 2 * number + u32::from(level == Level::One))
            };
            assert_eq!(number(0.0, 1.0), expected);
        }
        assert_eq!(bit(1.0, 0.0, 2).classify(0.25), Level::One);
        assert_eq!(bit(1.0, 0.0, 2).classify(0.75), Level::Zero);
    }

    #[test]
    fn each_bit_has_its_own_thresholds() {
        use Level::{One, Zero};
        let middle = bit(0.0, 1.0, 1);
        assert_eq!(middle.passes(0.1, 0.8), [(0.25, One), (0.5, Zero), (0.75, One)]);
        assert_eq!(middle.passes(2.0, 0.3), [(0.75, Zero), (0.5, One)]);
        assert_eq!(middle.passes(0.26, 0.49), []);
        assert_eq!(bit(1.0, 0.0, 2).passes(1.0, 0.0), [(0.5, One)]);
    }

    #[test]
    fn a_long_way_is_cut_short() {
        let fine = Bit { low: 0.0, high: 1.0, bits: 30, place: 0 };
        let passes = fine.passes(0.0, 1.0);
        assert_eq!(passes.len() as u64, MOST_CHANGES);
        assert_eq!(passes[0], (fine.width(), Level::One));
        assert_eq!(passes[63], (1.0 - fine.width(), Level::One));
    }
}
