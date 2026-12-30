//! `vmrf`: a carrier that bits modulate, with the settings of HSPICE.

use std::f64::consts::FRAC_1_SQRT_2;
use std::sync::Arc;

use ohmic_base::Span;
use ohmic_device::{Modulation, PulseFilter, Waveform};
use ohmic_syntax::Value;

use super::Parts;
use super::source::Part;
use crate::code;
use crate::elaborate::Elaborator;

/// Roll-off of the cosine filters unless given.
const ROLL_OFF: f64 = 0.35;
/// Bandwidth times bit time of the Gaussian filter unless given.
const GAUSS_PRODUCT: f64 = 0.3;
/// Most bits in a pattern.
const MOST_BITS: usize = 1 << 16;
/// The random patterns of ITU-T O.150: the length of the register and the place of its second tap.
const PATTERNS: [(&str, u32, u32); 4] =
    [("prbs7", 7, 6), ("prbs9", 9, 5), ("prbs11", 11, 9), ("prbs15", 15, 14)];

impl Elaborator {
    /// `vmrf(amp= freq= phase= mod=bpsk|qpsk filter=cos|rcos|gauss|none filcoef= rate= bitstream=
    /// td=)`.
    pub(super) fn modulated(&mut self, parts: &mut Parts<'_>, part: &Part) -> Option<Waveform> {
        let span = part.keyword.span;
        if !part.numbers.is_empty() {
            let message = "the settings of `vmrf` have names, such as `amp=1 freq=1g rate=10meg`";
            self.scopes.error(code::BAD_VALUE, message, span);
            return None;
        }
        let amplitude = self.setting(parts, "amp")?.unwrap_or(1.0);
        let frequency = self.setting(parts, "freq")?;
        let phase = self.setting(parts, "phase")?.unwrap_or(0.0);
        let rate = self.setting(parts, "rate")?;
        let delay = self.setting(parts, "td")?.unwrap_or(0.0);
        let is_quadrature = match self.name_setting(parts, "mod")? {
            None => true,
            Some((word, _)) if word == "qpsk" => true,
            Some((word, _)) if word == "bpsk" => false,
            Some((_, span)) => return self.wrong("`mod` is `bpsk` or `qpsk`", span),
        };
        let filter = self.pulse_filter(parts, span)?;
        let bits = match self.name_setting(parts, "bitstream")? {
            None => pattern("prbs9")?,
            Some((word, span)) => match pattern(&word).or_else(|| digits(&word)) {
                Some(bits) if bits.len() <= MOST_BITS => bits,
                _ => {
                    let message = "`bitstream` is `prbs7`, `prbs9`, `prbs11`, `prbs15`, or digits \
                                   that end with `b` for bits or `h` for hexadecimal ones";
                    return self.wrong(message, span);
                }
            },
        };
        let (Some(frequency), Some(rate)) = (frequency, rate) else {
            return self.wrong("`vmrf` needs `freq` and `rate`, the bits for each second", span);
        };
        let modulation = Modulation {
            amplitude,
            frequency,
            phase,
            symbol: if is_quadrature { 2.0 } else { 1.0 } / rate,
            delay,
            symbols: if is_quadrature { quadrature(&bits) } else { binary(&bits) },
            filter,
        };
        match modulation.check() {
            Ok(()) => Some(Waveform::Modulated(Arc::new(modulation))),
            Err(message) => self.wrong(&message, span),
        }
    }

    fn pulse_filter(&mut self, parts: &mut Parts<'_>, span: Span) -> Option<PulseFilter> {
        let coefficient = self.setting(parts, "filcoef")?;
        let filter = self.name_setting(parts, "filter")?;
        let (word, span) = filter.unwrap_or_else(|| ("none".to_owned(), span));
        Some(match word.as_str() {
            "none" if coefficient.is_some() => {
                return self.wrong("`filcoef` needs a `filter`: `cos`, `rcos` or `gauss`", span);
            }
            "cos" => PulseFilter::Cosine(coefficient.unwrap_or(ROLL_OFF)),
            "rcos" => PulseFilter::RootCosine(coefficient.unwrap_or(ROLL_OFF)),
            "gauss" => PulseFilter::Gauss(coefficient.unwrap_or(GAUSS_PRODUCT)),
            "none" => PulseFilter::Hold,
            _ => return self.wrong("`filter` is `cos`, `rcos`, `gauss` or `none`", span),
        })
    }

    /// An optional word written as `name=word`.
    #[allow(clippy::option_option, reason = "the outer level is an error that was reported")]
    fn name_setting(
        &mut self,
        parts: &mut Parts<'_>,
        name: &str,
    ) -> Option<Option<(String, Span)>> {
        match self.take(parts, &[name]) {
            None => Some(None),
            Some((_, [Value::Word(word)])) => Some(Some((word.text.clone(), word.span))),
            Some((key, _)) => self.wrong(&format!("`{name}` takes one word"), key.name.span),
        }
    }

    fn wrong<T>(&mut self, message: &str, span: Span) -> Option<T> {
        self.scopes.error(code::BAD_VALUE, message, span);
        None
    }
}

/// A random pattern, one period of a shift register with feedback.
fn pattern(name: &str) -> Option<Vec<bool>> {
    let &(_, length, tap) = PATTERNS.iter().find(|(own, ..)| *own == name)?;
    let mut register: u32 = (1 << length) - 1;
    let next = |_| {
        let bit = (register >> (length - 1) ^ register >> (tap - 1)) & 1;
        register = (register << 1 | bit) & ((1 << length) - 1);
        bit == 1
    };
    Some((0..(1 << length) - 1).map(next).collect())
}

/// Digits such as `0110b` or `5ah`, the first bit first.
fn digits(text: &str) -> Option<Vec<bool>> {
    if let Some(bits) = text.strip_suffix('b').filter(|bits| !bits.is_empty())
        && bits.bytes().all(|bit| matches!(bit, b'0' | b'1'))
    {
        return Some(bits.bytes().map(|bit| bit == b'1').collect());
    }
    let digits = text.strip_suffix('h').filter(|digits| !digits.is_empty())?;
    let digits: Option<Vec<u32>> = digits.chars().map(|digit| digit.to_digit(16)).collect();
    let bits = |digit: u32| [3, 2, 1, 0].map(|place| digit >> place & 1 == 1);
    Some(digits?.into_iter().flat_map(bits).collect())
}

fn binary(bits: &[bool]) -> Vec<[f64; 2]> {
    bits.iter().map(|&bit| [if bit { 1.0 } else { -1.0 }, 0.0]).collect()
}

/// Two bits for each symbol, the first in phase. A pattern with an odd number goes round twice.
fn quadrature(bits: &[bool]) -> Vec<[f64; 2]> {
    let part = |place: usize| {
        let bit = bits[place % bits.len()];
        if bit { FRAC_1_SQRT_2 } else { -FRAC_1_SQRT_2 }
    };
    let count = if bits.len().is_multiple_of(2) { bits.len() / 2 } else { bits.len() };
    (0..count).map(|k| [part(2 * k), part(2 * k + 1)]).collect()
}
