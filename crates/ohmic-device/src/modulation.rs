//! The envelopes of a carrier that bits modulate.
//!
//! Each symbol adds a pulse in its size, and the filter gives the pulse. The formulas are those of
//! Proakis and Salehi, Digital Communications, 5th edition, sections 3.4 and 9.2.

use std::f64::consts::{FRAC_1_PI, FRAC_1_SQRT_2, FRAC_PI_4, LN_2, PI, TAU};

/// How many symbols before and after its own a pulse reaches. It falls to zero smoothly over the
/// outer half, which keeps what the end adds to the spectrum far below any amplifier.
const REACH: i64 = 32;
/// Beyond this many symbols nothing is left of a Gaussian pulse with a product of bandwidth and
/// time from 0.1 on.
const GAUSS_REACH: i64 = 8;
/// The distance from a gap in a formula at which its limit replaces it.
const GAP: f64 = 1e-6;

/// A carrier `amplitude (i(t) cos(2 pi f t + phase) - q(t) sin(2 pi f t + phase))`, where `i` and `q`
/// are the sums of a pulse for each symbol. The symbols repeat without an end.
#[derive(Clone, Debug, PartialEq)]
pub struct Modulation {
    /// Factor on the symbols, in volts or amperes.
    pub amplitude: f64,
    /// That of the carrier in hertz.
    pub frequency: f64,
    /// That of the carrier in degrees.
    pub phase: f64,
    /// The duration of a symbol in seconds.
    pub symbol: f64,
    /// The time at which the first symbol begins.
    pub delay: f64,
    /// The values of `i` and `q` for each symbol.
    pub symbols: Vec<[f64; 2]>,
    /// The shape of the pulses.
    pub filter: PulseFilter,
}

/// The pulse of a symbol, whose middle is that of its time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PulseFilter {
    /// The value holds until the next symbol.
    Hold,
    /// A raised cosine over frequency with this roll-off, which is zero at the middle of all other
    /// symbols.
    Cosine(f64),
    /// The square root of it, for which the receiver has the same filter.
    RootCosine(f64),
    /// The value holds, behind a Gaussian filter with this product of bandwidth and symbol time.
    Gauss(f64),
}

impl Modulation {
    /// Checks the settings. The error says what is wrong.
    pub fn check(&self) -> Result<(), String> {
        let Self { amplitude, frequency, phase, symbol, delay, .. } = self;
        if [amplitude, phase, delay].iter().any(|value| !value.is_finite()) {
            return Err("vmrf has a value that is not finite".to_owned());
        }
        for (name, value) in [("freq", frequency), ("rate", symbol)] {
            if !(value.is_finite() && *value > 0.0) {
                return Err(format!("vmrf `{name}` must be greater than zero"));
            }
        }
        if self.symbols.is_empty() {
            return Err("vmrf needs bits for at least one symbol".to_owned());
        }
        match self.filter {
            PulseFilter::Hold => Ok(()),
            PulseFilter::Cosine(share) | PulseFilter::RootCosine(share) => {
                let is_good = share > 0.0 && share <= 1.0;
                is_good.then_some(()).ok_or_else(|| {
                    format!("vmrf `filcoef` = {share} must be above 0 and at most 1 for a cosine")
                })
            }
            PulseFilter::Gauss(product) => {
                let is_good = (0.1..=10.0).contains(&product);
                is_good
                    .then_some(())
                    .ok_or_else(|| format!("vmrf `filcoef` = {product} must be from 0.1 to 10"))
            }
        }
    }

    /// The value at `time`, with the symbols of the time `slow`.
    #[must_use]
    pub fn value(&self, time: f64, slow: f64) -> f64 {
        let [i, q] = self.envelope(slow);
        // Whole turns are taken off first, as the cosine of a large angle has fewer digits.
        let turns = (self.frequency * time).fract() + self.phase / 360.0;
        let (sin, cos) = (TAU * turns).sin_cos();
        i * cos - q * sin
    }

    /// The in-phase and the quadrature envelope.
    #[must_use]
    pub fn envelope(&self, time: f64) -> [f64; 2] {
        let place = (time - self.delay) / self.symbol;
        let own = place.floor() as i64;
        let symbol = |index: i64| {
            let count = self.symbols.len() as i64;
            self.symbols[index.rem_euclid(count) as usize]
        };
        if self.filter == PulseFilter::Hold {
            return symbol(own).map(|part| self.amplitude * part);
        }
        let reach = match self.filter {
            PulseFilter::Gauss(_) => GAUSS_REACH,
            _ => REACH,
        };
        let mut sum = [0.0; 2];
        for index in own - reach..=own + reach {
            let from_middle = place - index as f64 - 0.5;
            let size = self.amplitude * self.filter.pulse(from_middle);
            sum.iter_mut().zip(symbol(index)).for_each(|(sum, part)| *sum += size * part);
        }
        sum
    }

    /// The first change of a symbol after `time`, if the envelope jumps there.
    #[must_use]
    pub fn next_corner(&self, time: f64) -> Option<f64> {
        if self.filter != PulseFilter::Hold {
            return None;
        }
        let corner = |index: f64| self.delay + index * self.symbol;
        let index = ((time - self.delay) / self.symbol).floor();
        // Rounding may misplace `time` by one symbol.
        let least = time + 1e-9 * self.symbol + 8.0 * f64::EPSILON * time.abs();
        [index, index + 1.0, index + 2.0].into_iter().map(corner).find(|&corner| corner > least)
    }
}

impl PulseFilter {
    /// The pulse at a distance from its middle, in symbols.
    #[must_use]
    pub fn pulse(self, time: f64) -> f64 {
        match self {
            Self::Hold => f64::from(u8::from((-0.5..0.5).contains(&time))),
            Self::Cosine(share) => taper(time) * raised_cosine(share, time),
            Self::RootCosine(share) => taper(time) * root_cosine(share, time),
            Self::Gauss(product) => {
                let steep = PI * product * (2.0 / LN_2).sqrt();
                0.5 * (error_function(steep * (time + 0.5)) - error_function(steep * (time - 0.5)))
            }
        }
    }
}

/// 1 in the inner half of the reach, and 0 from its end on.
fn taper(time: f64) -> f64 {
    let reach = REACH as f64;
    match 2.0 * time.abs() / reach - 1.0 {
        place if place <= 0.0 => 1.0,
        place if place >= 1.0 => 0.0,
        place => 0.5 + 0.5 * (PI * place).cos(),
    }
}

fn raised_cosine(share: f64, time: f64) -> f64 {
    let sinc = |t: f64| if t.abs() < GAP { 1.0 } else { (PI * t).sin() / (PI * t) };
    let double = 2.0 * share * time;
    if (double.abs() - 1.0).abs() < GAP {
        return FRAC_PI_4 * sinc(0.5 / share);
    }
    sinc(time) * (PI * share * time).cos() / (1.0 - double * double)
}

/// The pulse with the square root of the spectrum of the raised cosine, for symbols of energy 1.
fn root_cosine(share: f64, time: f64) -> f64 {
    if time.abs() < GAP {
        return 1.0 - share + 4.0 * share * FRAC_1_PI;
    }
    let four = 4.0 * share * time;
    if (four.abs() - 1.0).abs() < GAP {
        let (sin, cos) = (FRAC_PI_4 / share).sin_cos();
        let two = 2.0 * FRAC_1_PI;
        return share * FRAC_1_SQRT_2 * ((1.0 + two) * sin + (1.0 - two) * cos);
    }
    let above = (PI * time * (1.0 - share)).sin() + four * (PI * time * (1.0 + share)).cos();
    above / (PI * time * (1.0 - four * four))
}

/// The error function, by the series 7.1.6 of Abramowitz and Stegun, whose terms are all positive.
fn error_function(x: f64) -> f64 {
    let size = x.abs();
    if size > 6.0 {
        return x.signum();
    }
    let (mut term, mut sum, mut order) = (size, size, 1.0);
    while term > f64::EPSILON * sum {
        order += 2.0;
        term *= 2.0 * size * size / order;
        sum += term;
    }
    x.signum() * (2.0 / PI.sqrt() * (-size * size).exp() * sum)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signal(filter: PulseFilter, symbols: Vec<[f64; 2]>) -> Modulation {
        let (amplitude, frequency, phase) = (2.0, 10.0, 0.0);
        Modulation { amplitude, frequency, phase, symbol: 1.0, delay: 0.0, symbols, filter }
    }

    fn close(actual: f64, expected: f64, error: f64) {
        assert!((actual - expected).abs() < error, "{actual} is not {expected}");
    }

    #[test]
    fn a_raised_cosine_meets_every_symbol_in_its_middle() {
        let symbols = vec![[1.0, 0.0], [-1.0, 1.0], [0.5, -0.5]];
        for filter in [PulseFilter::Cosine(0.5), PulseFilter::Cosine(0.22), PulseFilter::Hold] {
            let signal = signal(filter, symbols.clone());
            for k in -4..9_i32 {
                let expected = symbols[k.rem_euclid(3) as usize];
                let found = signal.envelope(f64::from(k) + 0.5);
                close(found[0], 2.0 * expected[0], 1e-9);
                close(found[1], 2.0 * expected[1], 1e-9);
            }
        }
    }

    #[test]
    fn two_root_filters_make_a_raised_cosine() {
        let (share, steps) = (0.35, 16);
        for shift in [0.0, 0.3, 1.0, 2.0, 2.6] {
            let sum: f64 = (-40 * steps..=40 * steps)
                .map(|at| f64::from(at) / f64::from(steps))
                .map(|t| {
                    let filter = PulseFilter::RootCosine(share);
                    filter.pulse(t) * filter.pulse(shift - t)
                })
                .sum();
            close(sum / f64::from(steps), raised_cosine(share, shift), 1e-4);
        }
    }

    #[test]
    fn gaps_of_the_formulas_are_filled() {
        for share in [0.25, 0.4, 1.0] {
            for (formula, gap) in [
                (raised_cosine as fn(f64, f64) -> f64, 0.5 / share),
                (raised_cosine, 0.0),
                (root_cosine, 0.25 / share),
                (root_cosine, 0.0),
            ] {
                close(formula(share, gap), formula(share, gap + 1e-4), 1e-3);
                close(formula(share, gap), formula(share, gap - 1e-4), 1e-3);
            }
        }
    }

    #[test]
    fn a_gaussian_pulse_is_a_smooth_hold() {
        close(error_function(0.5), 0.520_499_877_813_046_5, 1e-15);
        close(error_function(-2.0), -0.995_322_265_018_952_7, 1e-15);
        close(error_function(7.0), 1.0, 1e-15);
        // All pulses together hold a constant.
        let constant = signal(PulseFilter::Gauss(0.3), vec![[1.0, -1.0]]);
        let found = constant.envelope(0.37);
        close(found[0], 2.0, 1e-12);
        close(found[1], -2.0, 1e-12);
    }

    #[test]
    fn the_carrier_and_the_symbols_have_a_time_each() {
        let hold = signal(PulseFilter::Hold, vec![[1.0, 0.0], [0.0, 1.0]]);
        close(hold.value(0.2, 0.2), 2.0 * (TAU * 2.0).cos(), 1e-12);
        close(hold.value(0.225, 1.5), -2.0 * (TAU * 2.25).sin(), 1e-12);
        let corners: Vec<f64> =
            [-0.5, 0.0, 0.3, 1.0].iter().filter_map(|&time| hold.next_corner(time)).collect();
        assert_eq!(corners, [0.0, 1.0, 1.0, 2.0]);
        assert_eq!(signal(PulseFilter::Cosine(0.3), vec![[1.0; 2]]).next_corner(0.0), None);
    }

    #[test]
    fn impossible_settings_are_rejected() {
        let good = signal(PulseFilter::Cosine(0.3), vec![[1.0; 2]]);
        assert!(good.check().is_ok());
        for bad in [
            Modulation { symbol: 0.0, ..good.clone() },
            Modulation { frequency: f64::NAN, ..good.clone() },
            Modulation { amplitude: f64::INFINITY, ..good.clone() },
            Modulation { symbols: Vec::new(), ..good.clone() },
            Modulation { filter: PulseFilter::Cosine(1.5), ..good.clone() },
            Modulation { filter: PulseFilter::Gauss(0.0), ..good },
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
    }
}
