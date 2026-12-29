//! Random numbers by the algorithms that IEEE 1364-2005 prescribes in 17.9.3, so that every
//! simulator gives the same ones for a seed.
//!
//! Digital Verilog has whole numbers, [`Distribution::draw`]. Verilog-AMS 2.4 takes the same
//! algorithms for real ones in 9.13.3: [`Distribution::standard`].

/// The distributions of `$random` and its relatives. Their numbers follow in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Distribution {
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
    #[must_use]
    pub fn of(name: &str) -> Option<(Self, usize)> {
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
    pub fn draw(self, seed: &mut i32, [a, b]: [i32; 2]) -> (i32, u64) {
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
            Self::Student => nearest(source.student(a)),
            Self::Erlang => {
                let stages = a.min(MOST_STEPS);
                nearest(-f64::from(b) * source.product(stages).ln() / f64::from(stages))
            }
        };
        *seed = source.seed;
        (value, source.steps)
    }

    /// The next real number in a form that the usual one follows from by a sum and a product,
    /// and the seed after it:
    ///
    /// - uniform from 0 up to 1, normal with the mean 0 and the deviation 1, exponential with the
    ///   mean 1,
    /// - Erlang with so many stages as `shape` says, each with the mean 1, as their sum,
    /// - Poisson with the mean `shape`, chi-square and Student with so many degrees of freedom.
    ///
    /// The caller checks `shape`, see [`Self::largest_shape`]. For [`Self::Any`] the number is that
    /// of `$random`.
    #[must_use]
    pub fn standard(self, seed: i32, shape: f64) -> (f64, i32) {
        let mut source = Source { seed, steps: 0 };
        let count = shape as i32;
        let value = match self {
            Self::Any => f64::from(source.whole(i32::MIN, i32::MAX)),
            Self::Uniform => source.uniform(0.0, 1.0),
            Self::Normal => source.normal(0.0, 1.0),
            Self::Exponential => source.exponential(1.0),
            Self::Poisson => f64::from(source.poisson(shape)),
            Self::ChiSquare => source.chi_square(count),
            Self::Student => source.student(count),
            Self::Erlang => -source.product(count).ln(),
        };
        (value, source.seed)
    }

    /// The largest mean, number of degrees or number of stages for which the algorithm keeps to the
    /// distribution in a bearable time. Products of more numbers below 1 would end at 0.
    #[must_use]
    pub const fn largest_shape(self) -> f64 {
        match self {
            Self::Poisson | Self::Erlang => 500.0,
            _ => 10_000.0,
        }
    }
}

/// The next whole number from `low` to `high`, and the seed after it.
#[must_use]
pub fn whole_between(seed: i32, low: i32, high: i32) -> (i32, i32) {
    let mut source = Source { seed, steps: 0 };
    (source.whole(low, high), source.seed)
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

    fn student(&mut self, degrees: i32) -> f64 {
        let spread = (self.chi_square(degrees) / f64::from(degrees)).sqrt();
        self.normal(0.0, 1.0) / spread
    }

    /// The product of numbers between 0 and 1.
    fn product(&mut self, count: i32) -> f64 {
        (0..count).fold(1.0, |all, _| all * self.uniform(0.0, 1.0))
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

    /// Whole and real numbers come from the same algorithm, so they agree but for the rounding.
    #[test]
    fn real_numbers_are_those_of_the_whole_ones() {
        use Distribution::{ChiSquare, Erlang, Exponential, Normal, Poisson, Student, Uniform};
        let real = |kind: Distribution, unit: f64, [a, b]: [f64; 2]| match kind {
            Normal => a + b * unit,
            Exponential => a * unit,
            Erlang => b * unit / a,
            _ => unit,
        };
        let mut seed = 77;
        for _ in 0..200 {
            for (kind, numbers) in [
                (Normal, [1000, 300]),
                (Exponential, [5000, 0]),
                (Poisson, [6, 0]),
                (ChiSquare, [5, 0]),
                (ChiSquare, [4, 0]),
                (Student, [3, 0]),
                (Erlang, [3, 6000]),
            ] {
                let mut own = seed;
                let (whole, _) = kind.draw(&mut own, numbers);
                let (unit, next) = kind.standard(seed, f64::from(numbers[0]));
                let value = real(kind, unit, numbers.map(f64::from));
                assert_eq!((value.round(), next), (f64::from(whole), own), "{kind:?}");
                seed = next;
            }
        }
        // The first number of the standard, as a fraction of the whole range.
        let (share, next) = Uniform.standard(0, 0.0);
        assert!((share * 4_294_967_296.0 - 2_147_483_648.0 - 303_379_748.0).abs() < 1024.0);
        assert_eq!(whole_between(0, i32::MIN, i32::MAX), (303_379_748, next));
        assert_eq!(whole_between(9, 3, 3), (3, 9));
    }

    /// The mean and the variance of 100,000 numbers.
    fn moments(kind: Distribution, shape: f64) -> [f64; 2] {
        const COUNT: usize = 100_000;
        let mut seed = 1;
        let mut numbers = Vec::with_capacity(COUNT);
        for _ in 0..COUNT {
            let (value, next) = kind.standard(seed, shape);
            numbers.push(value);
            seed = next;
        }
        let mean = numbers.iter().sum::<f64>() / COUNT as f64;
        [mean, numbers.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / COUNT as f64]
    }

    #[test]
    fn real_numbers_have_the_moments_of_their_distribution() {
        // Mean, variance and fourth central moment by the formulas.
        for (kind, shape, mean, variance, fourth) in [
            (Distribution::Uniform, 0.0, 0.5, 1.0 / 12.0, 1.0 / 80.0),
            (Distribution::Normal, 0.0, 0.0, 1.0, 3.0),
            (Distribution::Exponential, 0.0, 1.0, 1.0, 9.0),
            (Distribution::Poisson, 4.5, 4.5, 4.5, 4.5 * (1.0 + 3.0 * 4.5)),
            (Distribution::Poisson, 500.0, 500.0, 500.0, 500.0 * 1501.0),
            (Distribution::ChiSquare, 5.0, 5.0, 10.0, 12.0 * 5.0 * 9.0),
            (Distribution::ChiSquare, 6.0, 6.0, 12.0, 12.0 * 6.0 * 10.0),
            (Distribution::Student, 12.0, 0.0, 1.2, 3.0 * 144.0 / (10.0 * 8.0)),
            (Distribution::Erlang, 3.0, 3.0, 3.0, 45.0),
            (Distribution::Erlang, 500.0, 500.0, 500.0, 3.0 * 500.0 * 502.0),
        ] {
            let found = moments(kind, shape);
            // Five standard errors.
            let count = 100_000_f64;
            let limits = [variance, fourth - variance * variance].map(|x| 5.0 * (x / count).sqrt());
            assert!((found[0] - mean).abs() < limits[0], "{kind:?} {shape}: mean {}", found[0]);
            assert!((found[1] - variance).abs() < limits[1], "{kind:?}: variance {}", found[1]);
        }
    }
}
