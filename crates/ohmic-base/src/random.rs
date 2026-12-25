//! A small seeded random generator for repeatable Monte Carlo runs.
//!
//! The generator is SplitMix64 (Steele, Lea and Flood, "Fast splittable
//! pseudorandom number generators", OOPSLA 2014): a 64-bit counter advanced by
//! the golden-ratio constant and scrambled. It is fast, has no weak seeds and
//! is small enough to check by hand. It is not suitable for cryptography.

/// The counter increment: 2^64 divided by the golden ratio, made odd.
const GOLDEN_GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;

/// The output scrambler of SplitMix64, a bijection on 64-bit integers.
const fn scramble(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A seeded stream of random numbers.
///
/// The same seed gives the same integers and uniform numbers on every
/// platform. Gaussian numbers go through the logarithm and cosine of the
/// platform, which may differ in the last digit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Random {
    state: u64,
}

impl Random {
    /// Creates the stream for `seed`.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// Creates the stream of run number `run` in a Monte Carlo analysis.
    ///
    /// Each run has its own stream, so its values do not depend on how many
    /// runs there are or on which thread computes them.
    #[must_use]
    pub const fn for_run(seed: u64, run: u64) -> Self {
        // Scrambling twice scatters neighbouring seeds and runs over the
        // period, where plain addition would make their streams overlap.
        Self { state: scramble(scramble(seed.wrapping_add(GOLDEN_GAMMA)) ^ scramble(!run)) }
    }

    /// The next 64 random bits.
    pub const fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(GOLDEN_GAMMA);
        scramble(self.state)
    }

    /// The next number spread evenly over `0 <= x < 1`, with 53 random bits.
    pub fn uniform(&mut self) -> f64 {
        const SCALE: f64 = 1.0 / (1_u64 << 53) as f64;
        (self.next_u64() >> 11) as f64 * SCALE
    }

    /// The next number from a normal distribution of mean 0 and deviation 1,
    /// by the Box-Muller transform.
    pub fn gaussian(&mut self) -> f64 {
        // The logarithm needs an argument above zero.
        let radius = (-2.0 * (1.0 - self.uniform()).ln()).sqrt();
        radius * (std::f64::consts::TAU * self.uniform()).cos()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_published_sequence() {
        // Widely published reference output for seed 1234567.
        let mut random = Random::new(1_234_567);
        let first: Vec<u64> = (0..5).map(|_| random.next_u64()).collect();
        assert_eq!(
            first,
            [
                6_457_827_717_110_365_317,
                3_203_168_211_198_807_973,
                9_817_491_932_198_370_423,
                4_593_380_528_125_082_431,
                16_408_922_859_458_223_821,
            ]
        );
    }

    /// Mean, variance and fourth moment of 200,000 numbers.
    fn moments(mut next: impl FnMut() -> f64) -> (f64, f64, f64) {
        let values: Vec<f64> = (0..200_000).map(|_| next()).collect();
        let count = values.len() as f64;
        let mean = values.iter().sum::<f64>() / count;
        let central = |power| values.iter().map(|x| (x - mean).powi(power)).sum::<f64>() / count;
        (mean, central(2), central(4))
    }

    #[test]
    fn distributions_have_the_right_moments() {
        // Limits are about five standard errors for this sample size.
        let mut random = Random::new(1);
        let (mean, variance, _) = moments(|| random.uniform());
        assert!((mean - 0.5).abs() < 0.0033, "{mean}");
        assert!((variance - 1.0 / 12.0).abs() < 0.0009, "{variance}");
        let (mean, variance, fourth) = moments(|| random.gaussian());
        assert!(mean.abs() < 0.0112, "{mean}");
        assert!((variance - 1.0).abs() < 0.016, "{variance}");
        assert!((fourth - 3.0).abs() < 0.11, "{fourth}");
    }

    #[test]
    fn first_draws_of_consecutive_runs_are_uncorrelated() {
        // The usual failure of per-run seeding is that run k + 1 resembles run k.
        let first: Vec<f64> =
            (0..100_000).map(|run| Random::for_run(7, run).uniform() - 0.5).collect();
        let covariance =
            first.windows(2).map(|pair| pair[0] * pair[1]).sum::<f64>() / first.len() as f64;
        assert!((covariance * 12.0).abs() < 0.016, "{covariance}");
        assert_ne!(Random::for_run(1, 0), Random::for_run(0, 1));
    }
}
