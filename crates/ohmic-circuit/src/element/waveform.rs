//! Waveforms of independent sources, with the defaults of ngspice.

use ohmic_base::Dialect;
use ohmic_device::Waveform;

use super::Parts;
use super::source::Part;
use crate::code;
use crate::elaborate::Elaborator;

/// Used for defaults without a `.tran`. Then no analysis follows the waveform.
const NO_TRANSIENT: (f64, f64) = (1.0, 1.0);

impl Elaborator {
    pub(super) fn waveform(&mut self, parts: &mut Parts<'_>, part: &Part) -> Option<Waveform> {
        let keyword = part.keyword.text.as_str();
        let is_hspice = self.scopes.dialect == Dialect::Hspice;
        let most = match keyword {
            "am" if is_hspice => 5,
            "pulse" | "sffm" | "am" => 8,
            "sin" | "sine" | "exp" => 6,
            "trnoise" | "trrandom" => return self.random_waveform(parts, part),
            "pwl" => return self.piecewise(parts, part),
            "vmrf" => return self.modulated(parts, part),
            "external" if part.numbers.is_empty() => {
                return Some(Waveform::External { points: [].into() });
            }
            "external" => {
                let message = "`external` takes no values: a program sets them";
                self.scopes.error(code::BAD_VALUE, message, part.keyword.span);
                return None;
            }
            _ => {
                let message = format!("the source function `{keyword}` is not supported");
                self.scopes.error(code::UNSUPPORTED, message, part.keyword.span);
                return None;
            }
        };
        let mut numbers = &part.numbers[..];
        // KiCad writes the magnitude of `.ac` as a seventh value, too, and ngspice skips it.
        let has_seventh = most == 6 && numbers.len() == 7 && keyword != "exp";
        if has_seventh && !is_hspice && numbers[6] == 0.0 {
            // No number of cycles in `LTspice`, where the sine then goes on.
            numbers = &numbers[..6];
        } else if has_seventh && self.scopes.dialect.is_ngspice() {
            let message = format!("`{keyword}` takes 2 to 6 values, so the seventh is left out");
            self.scopes.warn(code::WAVEFORM_ADJUSTED, message, part.keyword.span);
            numbers = &numbers[..6];
        }
        if numbers.len() < 2 || numbers.len() > most {
            let message = format!("`{keyword}` takes 2 to {most} values, not {}", numbers.len());
            self.scopes.error(code::BAD_VALUE, message, part.keyword.span);
            return None;
        }
        let times = self.transient.unwrap_or(NO_TRANSIENT);
        match keyword {
            "pulse" => Some(pulse(numbers, times)),
            "exp" => Some(exponential(numbers, times)),
            "sffm" => Some(self.frequency_modulated(part, times)),
            "am" if is_hspice => Some(modulated_as_in_hspice(numbers, times)),
            "am" => Some(amplitude_modulated(numbers, times)),
            _ => Some(sine(numbers, times)),
        }
    }

    fn frequency_modulated(&mut self, part: &Part, (_, stop): (f64, f64)) -> Waveform {
        let value = |index: usize| part.numbers.get(index).copied();
        let fc = value(2).unwrap_or(5.0 / stop);
        let fs = value(4).filter(|fs| *fs != 0.0).unwrap_or(500.0 / stop);
        let mdi = value(3).unwrap_or(90.0);
        // A larger index would make the frequency negative.
        let limited = mdi.min(fc / fs).max(0.0);
        if limited != mdi && value(3).is_some() {
            let message = format!("the modulation index {mdi} is limited to {limited}");
            self.scopes.warn(code::WAVEFORM_ADJUSTED, message, part.keyword.span);
        }
        let [vo, va] = [part.numbers[0], part.numbers[1]];
        let (td, phases) = delay_and_phases(&part.numbers);
        Waveform::Sffm { vo, va, fc, mdi: limited, fs, td, phases }
    }

    /// `pwl(t1 v1 t2 v2 ...) r=start td=delay`.
    fn piecewise(&mut self, parts: &mut Parts<'_>, part: &Part) -> Option<Waveform> {
        let (pairs, rest) = part.numbers.as_chunks::<2>();
        if pairs.is_empty() || !rest.is_empty() {
            let message = "`pwl` needs pairs of a time and a value";
            self.scopes.error(code::BAD_VALUE, message, part.keyword.span);
            return None;
        }
        let points: Vec<(f64, f64)> = pairs.iter().map(|&[time, value]| (time, value)).collect();
        if let Some(pair) = points.windows(2).find(|pair| pair[1].0 < pair[0].0) {
            let message = format!("the time {} comes after {}", pair[1].0, pair[0].0);
            self.scopes.error(code::BAD_VALUE, message, part.keyword.span);
            return None;
        }
        if let Some(pair) = points.windows(2).find(|pair| pair[1].0 == pair[0].0) {
            let message = format!("`pwl` jumps at {} s; a short ramp is safer", pair[0].0);
            self.scopes.warn(code::WAVEFORM_ADJUSTED, message, part.keyword.span);
        }
        let delay = self.setting(parts, "td")?.unwrap_or(0.0);
        // As in ngspice, a negative start means no repetition.
        let repeat = self.setting(parts, "r")?.filter(|start| *start >= -0.5);
        if let Some(start) = repeat {
            let last = points.len() - 1;
            if !points[..last].iter().any(|point| point.0 == start) || start >= points[last].0 {
                let message = format!("`r` is {start}, but must be a time point before the last");
                self.scopes.error(code::BAD_VALUE, message, part.keyword.span);
                return None;
            }
        }
        Some(Waveform::Pwl { points, repeat, delay })
    }

    /// An optional number written as `name=value`.
    #[allow(clippy::option_option, reason = "the outer level is an error that was reported")]
    pub(super) fn setting(&mut self, parts: &mut Parts<'_>, name: &str) -> Option<Option<f64>> {
        match self.take(parts, &[name]) {
            None => Some(None),
            Some((_, [value])) => self.scopes.number(parts.scope, value).map(Some),
            Some((key, _)) => {
                let message = format!("`{name}` takes one value");
                self.scopes.error(code::BAD_VALUE, message, key.name.span);
                None
            }
        }
    }
}

/// The last three values of `sffm` and `am`.
fn delay_and_phases(numbers: &[f64]) -> (f64, [f64; 2]) {
    let value = |index: usize| numbers.get(index).copied().unwrap_or(0.0);
    (value(5), [value(6), value(7)])
}

fn amplitude_modulated(numbers: &[f64], (_, stop): (f64, f64)) -> Waveform {
    let value = |index: usize| numbers.get(index).copied();
    let (td, phases) = delay_and_phases(numbers);
    Waveform::Am {
        vo: numbers[0],
        vmo: numbers[1],
        vma: value(2).unwrap_or(1.0),
        fm: value(3).unwrap_or(5.0 / stop),
        fc: value(4).unwrap_or(500.0 / stop),
        td,
        phases,
    }
}

/// `am(sa oc fm fc td)` of HSPICE: `sa (oc + sin(fm)) sin(fc)`.
fn modulated_as_in_hspice(numbers: &[f64], (_, stop): (f64, f64)) -> Waveform {
    let value = |index: usize| numbers.get(index).copied();
    let (amplitude, offset) = (numbers[0], numbers[1]);
    Waveform::Am {
        vo: 0.0,
        vmo: amplitude * offset,
        vma: amplitude,
        fm: value(2).unwrap_or(1.0 / stop),
        fc: value(3).unwrap_or(0.0),
        td: value(4).unwrap_or(0.0),
        phases: [0.0; 2],
    }
}

fn pulse(numbers: &[f64], (step, stop): (f64, f64)) -> Waveform {
    let value = |index: usize| numbers.get(index).copied();
    let positive =
        |index: usize, default: f64| value(index).filter(|x| *x > 0.0).unwrap_or(default);
    // With rise and fall times but no width, ngspice makes a triangle.
    let default_width = if numbers.len() == 5 { 0.0 } else { stop };
    Waveform::Pulse {
        v1: numbers[0],
        v2: numbers[1],
        td: value(2).unwrap_or(0.0),
        tr: positive(3, step),
        tf: positive(4, step),
        pw: value(5).filter(|width| *width >= 0.0).unwrap_or(default_width),
        per: positive(6, stop),
        np: positive(7, f64::INFINITY),
    }
}

fn sine(numbers: &[f64], (_, stop): (f64, f64)) -> Waveform {
    let value = |index: usize| numbers.get(index).copied();
    Waveform::Sin {
        vo: numbers[0],
        va: numbers[1],
        freq: value(2).filter(|freq| *freq != 0.0).unwrap_or(1.0 / stop),
        td: value(3).unwrap_or(0.0),
        theta: value(4).unwrap_or(0.0),
        phase: value(5).unwrap_or(0.0),
    }
}

fn exponential(numbers: &[f64], (step, _): (f64, f64)) -> Waveform {
    let nonzero = |index: usize, default: f64| {
        numbers.get(index).copied().filter(|x| *x != 0.0).unwrap_or(default)
    };
    let td1 = nonzero(2, step);
    Waveform::Exp {
        v1: numbers[0],
        v2: numbers[1],
        td1,
        tau1: nonzero(3, step),
        td2: nonzero(4, td1 + step),
        tau2: nonzero(5, step),
    }
}
