//! Functions that draw random numbers, for the tolerances of Monte Carlo runs.

use ohmic_base::Random;

/// What a random function such as `agauss` can give.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Distribution {
    /// The middle.
    pub nominal: f64,
    /// The distance from there to what the netlist calls the variation. A normal distribution goes
    /// beyond it.
    pub reach: f64,
    /// The standard deviation.
    pub deviation: f64,
    /// The fourth moment as a multiple of the fourth power of the standard deviation.
    pub kurtosis: f64,
}

impl Distribution {
    /// The kurtosis of a normal distribution.
    pub const NORMAL: f64 = 3.0;
    /// The kurtosis if every value between two ends is equally likely.
    pub const EVEN: f64 = 1.8;
}

/// A distribution around a nominal value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Draw {
    /// `agauss(nominal, variation, sigma)`: the variation is `sigma` deviations.
    Gaussian,
    /// `gauss(...)`: the same with the variation as a part of the nominal value.
    RelativeGaussian,
    /// `aunif(nominal, variation)`: evenly spread.
    Uniform,
    /// `unif(...)`: the same with the variation as a part of the nominal value.
    RelativeUniform,
    /// `limit(nominal, variation)`: one of the two ends.
    Ends,
}

impl Draw {
    /// The function called `name` with this many arguments. `limit` with three
    /// is an ordinary function.
    pub(super) fn from_name(name: &str, arguments: usize) -> Option<Self> {
        Some(match name {
            "agauss" => Self::Gaussian,
            "gauss" => Self::RelativeGaussian,
            "aunif" => Self::Uniform,
            "unif" => Self::RelativeUniform,
            "limit" if arguments == 2 => Self::Ends,
            _ => return None,
        })
    }

    /// How many arguments the function takes.
    pub(super) const fn arguments(self) -> usize {
        match self {
            Self::Gaussian | Self::RelativeGaussian => 3,
            Self::Uniform | Self::RelativeUniform | Self::Ends => 2,
        }
    }

    /// What the function can give. `sigma` only matters to the Gaussian distributions.
    pub(super) fn distribution(self, nominal: f64, by: f64, sigma: f64) -> Distribution {
        let reach = match self {
            Self::RelativeGaussian | Self::RelativeUniform => nominal * by,
            Self::Gaussian | Self::Uniform | Self::Ends => by,
        };
        let (deviations, kurtosis) = match self {
            Self::Gaussian | Self::RelativeGaussian => (sigma, Distribution::NORMAL),
            Self::Uniform | Self::RelativeUniform => (3.0_f64.sqrt(), Distribution::EVEN),
            Self::Ends => (1.0, 1.0),
        };
        let deviation = (reach / deviations).abs();
        Distribution { nominal, reach: reach.abs(), deviation, kurtosis }
    }

    /// The next value. `sigma` only matters to the Gaussian distributions.
    pub(super) fn value(self, random: &mut Random, nominal: f64, by: f64, sigma: f64) -> f64 {
        let even = |random: &mut Random| 2.0 * random.uniform() - 1.0;
        match self {
            Self::Gaussian => nominal + by / sigma * random.gaussian(),
            Self::RelativeGaussian => nominal + nominal * by / sigma * random.gaussian(),
            Self::Uniform => nominal + by * even(random),
            Self::RelativeUniform => nominal + nominal * by * even(random),
            Self::Ends if even(random) < 0.0 => nominal - by,
            Self::Ends => nominal + by,
        }
    }
}
