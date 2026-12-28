//! Random numbers by the algorithms that IEEE 1364-2005 prescribes in 17.9.3, so that every
//! simulator gives the same ones for a seed.

/// The distributions of `$random` and its relatives. Their numbers follow in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Distribution {
    /// `$random`: all numbers of 32 bits.
    Any,
    /// The least and the greatest number.
    Uniform,
    /// The mean and the standard deviation.
    Normal,
    /// The mean.
    Exponential,
    /// The mean.
    Poisson,
    /// The degrees of freedom.
    ChiSquare,
    /// The degrees of freedom.
    Student,
    /// The number of stages and the mean.
    Erlang,
}

impl Distribution {
    /// The distribution of a system function, and how many numbers it takes after the seed.
    pub(crate) fn of(name: &str) -> Option<(Self, usize)> {
        Some(match name {
            "$random" => (Self::Any, 0),
            "$dist_uniform" => (Self::Uniform, 2),
            "$dist_normal" => (Self::Normal, 2),
            "$dist_exponential" => (Self::Exponential, 1),
            "$dist_poisson" => (Self::Poisson, 1),
            "$dist_chi_square" => (Self::ChiSquare, 1),
            "$dist_t" => (Self::Student, 1),
            "$dist_erlang" => (Self::Erlang, 2),
            _ => return None,
        })
    }

    /// Whether a number after the seed has to be greater than 0.
    const fn needs_positive(self) -> bool {
        !matches!(self, Self::Any | Self::Uniform | Self::Normal)
    }

    /// The next number, and how many steps that took. The seed changes.
    pub(crate) fn draw(self, seed: &mut i32, [a, b]: [i32; 2]) -> (i32, u64) {
        let mut source = Source { seed: *seed, steps: 0 };
        // Without a meaning there is no number, and the seed stays.
        let is_wrong = self.needs_positive() && a <= 0;
        let value = match self {
            _ if is_wrong => 0,
            Self::Any => source.whole(i32::MIN, i32::MAX),
            Self::Uniform => source.whole(a, b),
            Self::Normal => nearest(source.normal(f64::from(a), f64::from(b))),
            Self::Exponential => nearest(source.exponential(f64::from(a))),
            Self::Poisson => source.poisson(f64::from(a)),
            Self::ChiSquare => nearest(source.chi_square(a)),
            Self::Student => {
                let spread = (source.chi_square(a) / f64::from(a)).sqrt();
                nearest(source.normal(0.0, 1.0) / spread)
            }
            Self::Erlang => {
                let stages = a.min(MOST_STEPS);
                let product = (0..stages).fold(1.0, |all, _| all * source.uniform(0.0, 1.0));
                nearest(-f64::from(b) * product.ln() / f64::from(stages))
            }
        };
        *seed = source.seed;
        (value, source.steps)
    }
}

/// How many numbers a sum may have. A model could ask for billions.
const MOST_STEPS: i32 = 1 << 20;

/// Rounds halves away from zero.
fn nearest(value: f64) -> i32 {
    value.round() as i32
}

struct Source {
    seed: i32,
    steps: u64,
}

impl Source {
    /// A number from `low` up to `high`, which it does not reach.
    fn uniform(&mut self, low: f64, high: f64) -> f64 {
        self.steps += 1;
        if self.seed == 0 {
            self.seed = 259_341_593;
        }
        self.seed = self.seed.wrapping_mul(69_069).wrapping_add(1);
        // The upper bits become the fraction of a short number from 1 to 2.
        let short = f64::from(f32::from_bits(self.seed.cast_unsigned() >> 9 | 0x3f80_0000));
        let number = short + short * f64::from(f32::EPSILON);
        (high - low) * (number - 1.0) + low
    }

    /// A whole number from `low` to `high`, both included.
    fn whole(&mut self, low: i32, high: i32) -> i32 {
        if low >= high {
            return low;
        }
        let down = |value: f64| if value >= 0.0 { value as i64 } else { (value - 1.0) as i64 };
        let (first, last) = (i64::from(low), i64::from(high));
        let number = if high != i32::MAX {
            down(self.uniform(first as f64, (last + 1) as f64)).clamp(first, last)
        } else if low != i32::MIN {
            down(self.uniform((first - 1) as f64, last as f64) + 1.0).clamp(first, last)
        } else {
            let share =
                (self.uniform(first as f64, last as f64) + 2_147_483_648.0) / 4_294_967_295.0;
            down(share * 4_294_967_296.0 - 2_147_483_648.0).clamp(first, last)
        };
        number as i32
    }

    fn normal(&mut self, mean: f64, deviation: f64) -> f64 {
        loop {
            let (a, b) = (self.uniform(-1.0, 1.0), self.uniform(-1.0, 1.0));
            let square = a * a + b * b;
            if square < 1.0 && square != 0.0 {
                return a * (-2.0 * square.ln() / square).sqrt() * deviation + mean;
            }
        }
    }

    fn exponential(&mut self, mean: f64) -> f64 {
        let share = self.uniform(0.0, 1.0);
        if share == 0.0 { 0.0 } else { -share.ln() * mean }
    }

    fn poisson(&mut self, mean: f64) -> i32 {
        let least = (-mean).exp();
        let mut product = self.uniform(0.0, 1.0);
        let mut count = 0;
        while least < product && count < MOST_STEPS {
            count += 1;
            product *= self.uniform(0.0, 1.0);
        }
        count
    }

    fn chi_square(&mut self, degrees: i32) -> f64 {
        let mut sum = 0.0;
        if degrees % 2 == 1 {
            sum = self.normal(0.0, 1.0).powi(2);
        }
        (0..(degrees / 2).min(MOST_STEPS)).fold(sum, |sum, _| sum + 2.0 * self.exponential(1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_numbers_are_those_of_the_standard() {
        let mut seed = 0;
        let mut draw = || Distribution::Any.draw(&mut seed, [0, 0]).0;
        assert_eq!([draw(), draw(), draw()], [303_379_748, -1_064_739_199, -2_071_669_239]);
    }

    #[test]
    fn numbers_stay_in_their_range() {
        let mut seed = 5;
        for (low, high) in [(0, 9), (-3, i32::MAX), (i32::MIN, 4), (7, 7), (9, 2)] {
            for _ in 0..200 {
                let (value, _) = Distribution::Uniform.draw(&mut seed, [low, high]);
                assert!((low..=high.max(low)).contains(&value), "{value}");
            }
        }
        assert_eq!(Distribution::Poisson.draw(&mut seed, [0, 0]).0, 0);
    }
}
