//! The confidence interval of a share, for a few failures among many samples.

/// A range that contains the true share with some confidence.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interval {
    /// The lower end, from 0.
    pub low: f64,
    /// The upper end, up to 1.
    pub high: f64,
}

impl Interval {
    /// The exact interval of Clopper and Pearson (Biometrika 26, 1934) for the share of `good`
    /// among `total` independent samples. It has two sides, and contains the true share with at
    /// least this `confidence`, such as 0.95, however small the numbers are.
    ///
    /// ```
    /// use ohmic_session::verify::Interval;
    ///
    /// // Without a failure among 300, the true share is hardly below 1 - 3.7/300.
    /// let share = Interval::of_share(300, 300, 0.95);
    /// assert!((share.low - 0.025_f64.powf(1.0 / 300.0)).abs() < 1e-12);
    /// assert_eq!(share.high, 1.0);
    /// ```
    #[must_use]
    pub fn of_share(good: usize, total: usize, confidence: f64) -> Self {
        let tail = (1.0 - confidence) / 2.0;
        let (good, bad) = (good.min(total) as f64, total.saturating_sub(good) as f64);
        // The chance of so many good ones or more grows with the share.
        let low = if good == 0.0 { 0.0 } else { solve(|p| beta(p, good, bad + 1.0) < tail) };
        let high = if bad == 0.0 { 1.0 } else { solve(|p| beta(p, good + 1.0, bad) < 1.0 - tail) };
        Self { low, high }
    }

    /// How far the ends lie apart.
    #[must_use]
    pub fn width(self) -> f64 {
        self.high - self.low
    }
}

/// Where a condition that holds at 0 ends to hold, by bisection between 0 and 1.
fn solve(is_below: impl Fn(f64) -> bool) -> f64 {
    let (mut low, mut high) = (0.0, 1.0);
    // More steps than a number between 0 and 1 has bits.
    for _ in 0..64 {
        let middle = f64::midpoint(low, high);
        if is_below(middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
    f64::midpoint(low, high)
}

/// The regularised incomplete beta function for `x` from 0 to 1 and positive `a` and `b`: the
/// continued fraction of DLMF 8.17.22, which converges fast on this side of the mean.
fn beta(x: f64, a: f64, b: f64) -> f64 {
    if x <= 0.0 || x >= 1.0 {
        return x.clamp(0.0, 1.0);
    }
    if x > (a + 1.0) / (a + b + 2.0) {
        return 1.0 - beta(1.0 - x, b, a);
    }
    let scale = ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b) + a * x.ln() + b * (-x).ln_1p();
    scale.exp() * fraction(x, a, b) / a
}

/// The continued fraction, evaluated from its start by the method of Lentz.
fn fraction(x: f64, a: f64, b: f64) -> f64 {
    const MOST_TERMS: usize = 100_000;
    let nonzero = |value: f64| if value.abs() < 1e-300 { 1e-300 } else { value };
    let (mut c, mut d) = (1.0, 1.0 / nonzero(1.0 - (a + b) * x / (a + 1.0)));
    let mut value = d;
    for index in 1..MOST_TERMS {
        let m = index as f64;
        let even = m * (b - m) * x / ((a + 2.0 * m - 1.0) * (a + 2.0 * m));
        let odd = -(a + m) * (a + b + m) * x / ((a + 2.0 * m) * (a + 2.0 * m + 1.0));
        let mut change = 1.0;
        for term in [even, odd] {
            d = 1.0 / nonzero(1.0 + term * d);
            c = nonzero(1.0 + term / c);
            change = c * d;
            value *= change;
        }
        if (change - 1.0).abs() < 1e-15 {
            break;
        }
    }
    value
}

/// The logarithm of the gamma function for positive numbers: the series of Stirling (DLMF
/// 5.11.1), after a step to where eight digits of it are enough.
fn ln_gamma(x: f64) -> f64 {
    const TERMS: [f64; 6] =
        [1.0 / 12.0, -1.0 / 360.0, 1.0 / 1260.0, -1.0 / 1680.0, 1.0 / 1188.0, -691.0 / 360_360.0];
    let (mut x, mut product) = (x, 1.0);
    while x < 15.0 {
        product *= x;
        x += 1.0;
    }
    let inverse = (x * x).recip();
    let series = TERMS.iter().rev().fold(0.0, |sum: f64, term| sum.mul_add(inverse, *term)) / x;
    let half_ln_tau = 0.5 * std::f64::consts::TAU.ln();
    (x - 0.5) * x.ln() - x + half_ln_tau + series - f64::ln(product)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logarithms_of_factorials() {
        let mut sum = 0.0;
        for n in 1..200 {
            sum += f64::from(n).ln();
            let found = ln_gamma(f64::from(n) + 1.0);
            assert!((found - sum).abs() <= 1e-13 * sum.max(1.0), "{n}: {found} {sum}");
        }
        assert!((ln_gamma(0.5) - 0.5 * std::f64::consts::PI.ln()).abs() < 1e-14);
    }

    /// The chance of each number of good ones among `total`, from sums of logarithms.
    fn chances(total: usize, share: f64) -> Vec<f64> {
        let mut sums = vec![0.0];
        for n in 1..=total {
            sums.push(sums[n - 1] + (n as f64).ln());
        }
        let chance = |good: usize| {
            let bad = total - good;
            let ways = sums[total] - sums[good] - sums[bad];
            (ways + good as f64 * share.ln() + bad as f64 * (-share).ln_1p()).exp()
        };
        (0..=total).map(chance).collect()
    }

    #[test]
    fn the_ends_leave_exactly_half_of_the_error_on_each_side() {
        for (good, total) in [(1, 2), (3, 10), (9, 10), (48, 50), (199, 200), (600, 1000)] {
            for confidence in [0.8, 0.95, 0.999] {
                let tail = (1.0 - confidence) / 2.0;
                let Interval { low, high } = Interval::of_share(good, total, confidence);
                let above: f64 = chances(total, low)[good..].iter().sum();
                let below: f64 = chances(total, high)[..=good].iter().sum();
                assert!((above / tail - 1.0).abs() < 1e-9, "{good} of {total}: {above}");
                assert!((below / tail - 1.0).abs() < 1e-9, "{good} of {total}: {below}");
            }
        }
    }

    #[test]
    fn intervals_agree_with_exact_fractions() {
        // Binomial sums in whole numbers and fractions, made with Python.
        for (good, total, low, high) in [
            (98, 100, 0.929_616_067_528_929_8, 0.997_568_663_176_057_9),
            (5, 8, 0.244_863_216_366_551_4, 0.914_766_585_862_746_5),
            (0, 30, 0.0, 0.115_703_308_222_027_79),
            (195, 200, 0.942_625_648_873_154_4, 0.991_833_833_809_157_9),
        ] {
            let found = Interval::of_share(good, total, 0.95);
            assert!((found.low - low).abs() < 1e-13, "{good} of {total}: {found:?}");
            assert!((found.high - high).abs() < 1e-13, "{good} of {total}: {found:?}");
        }
    }

    #[test]
    fn intervals_contain_the_true_share_often_enough() {
        // The exact chance, over all numbers of good ones, that the interval has the true share.
        for total in [1, 5, 20, 100] {
            let found: Vec<_> =
                (0..=total).map(|good| Interval::of_share(good, total, 0.95)).collect();
            for share in [0.01, 0.3, 0.5, 0.9, 0.99, 0.999] {
                let chances = chances(total, share);
                let is_in = |good: &usize| (found[*good].low..=found[*good].high).contains(&share);
                let covered: f64 = (0..=total).filter(is_in).map(|good| chances[good]).sum();
                assert!(covered >= 0.95 - 1e-9, "{share} of {total}: {covered}");
            }
        }
    }

    #[test]
    fn large_numbers_and_ends() {
        assert_eq!(Interval::of_share(0, 10, 0.95).low, 0.0);
        let none = Interval::of_share(0, 0, 0.95);
        assert_eq!((none.low, none.high), (0.0, 1.0));
        // With many of both kinds the normal distribution is close.
        let found = Interval::of_share(900_000, 1_000_000, 0.95);
        let error = 1.959_964 * (0.9_f64 * 0.1 / 1e6).sqrt();
        assert!((found.low - (0.9 - error)).abs() < 3e-6, "{found:?}");
        assert!((found.high - (0.9 + error)).abs() < 3e-6, "{found:?}");
    }
}
