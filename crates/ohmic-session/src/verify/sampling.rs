//! How many random samples there are, and when they are enough.

use ohmic_base::Diagnostic;
use ohmic_syntax::settings::{
    BAD_STATEMENT, BAD_VALUE, Line, Read, assignments, number, share, single,
};
use ohmic_syntax::{Arg, Value, Word};

use super::binomial::Interval;
use crate::MAX_POINTS;

/// The number of samples at which a run can stop for the first time.
const FIRST_LOOK: usize = 50;

/// What `.samples` asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sampling {
    /// The number of samples, or the most of them if the run can stop early.
    pub count: usize,
    /// The seed. Without one it is that of the netlist, which is 1 if it gives none.
    pub seed: Option<u64>,
    /// How sure the interval of the yield is, such as 0.95.
    pub confidence: f64,
    /// The yield that is necessary. Without one no sample may fail.
    pub required: Option<f64>,
    /// Stops as soon as the interval of the yield is this narrow.
    pub width: Option<f64>,
    /// Stops as soon as the yield is clearly high enough or too low.
    pub stops_when_decided: bool,
}

/// Why a run took fewer samples than asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The interval of the yield is narrow enough.
    Narrow,
    /// The yield is clearly too low.
    Missed,
    /// The yield is clearly high enough.
    Reached,
}

/// How a yield compares with the one that is necessary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// It is high enough, or every limit holds.
    Pass,
    /// It is too low, or a limit is missed.
    Miss,
    /// The samples are too few to tell, or the run was interrupted. This is no pass.
    Undecided,
}

impl Sampling {
    /// The numbers of samples after which the results decide whether to go on. They are fixed
    /// before the run, so that their number is known. The last one is the end.
    #[must_use]
    pub fn looks(&self) -> Vec<usize> {
        let mut looks = Vec::new();
        if self.width.is_some() || self.stops_when_decided {
            let mut next = FIRST_LOOK;
            while next < self.count {
                looks.push(next);
                next += next.div_ceil(2);
            }
        }
        looks.push(self.count);
        looks
    }

    /// The interval of a share at one of these looks. Every look has an equal part of the
    /// error, so that all their intervals together hold with the confidence that was asked for,
    /// and thus also the one at which the run stops.
    #[must_use]
    pub fn interval(&self, good: usize, total: usize) -> Interval {
        let error = (1.0 - self.confidence) / self.looks().len() as f64;
        Interval::of_share(good, total, 1.0 - error)
    }

    /// What so many good samples say.
    #[must_use]
    pub fn verdict(&self, good: usize, total: usize) -> Verdict {
        let Some(required) = self.required else {
            return if good < total { Verdict::Miss } else { Verdict::Pass };
        };
        let Interval { low, high } = self.interval(good, total);
        if low >= required {
            Verdict::Pass
        } else if high < required {
            Verdict::Miss
        } else {
            Verdict::Undecided
        }
    }

    /// Whether the run can end at a look before the last one.
    pub(super) fn stop(&self, good: usize, total: usize) -> Option<Stop> {
        let is_narrow = |width| self.interval(good, total).width() <= width;
        let verdict = self.verdict(good, total);
        // Without a yield to reach, samples without a failure can still be followed by one.
        let is_reached = self.required.is_some() && verdict == Verdict::Pass;
        // Whoever only wants to know the yield exactly does not care about single failures.
        let is_missed =
            verdict == Verdict::Miss && (self.stops_when_decided || self.required.is_some());
        if is_missed {
            Some(Stop::Missed)
        } else if is_reached && self.stops_when_decided {
            Some(Stop::Reached)
        } else {
            self.width.is_some_and(is_narrow).then_some(Stop::Narrow)
        }
    }
}

/// Reads `.samples count seed=... confidence=... yield=... width=... stop=decided`.
pub(super) fn sampling(reader: &Line<'_>) -> Read<Sampling> {
    let (_, span, rest) = reader.subject("the number of samples")?;
    let Some(Arg::Value(Value::Word(count))) = reader.command.args.first() else {
        return Err(Diagnostic::error(BAD_VALUE, "expected a number of samples", span));
    };
    let count = whole(count, 1.0, MAX_POINTS as f64)? as usize;
    let mut sampling = Sampling {
        count,
        seed: None,
        confidence: 0.95,
        required: None,
        width: None,
        stops_when_decided: false,
    };
    for (name, values) in assignments(rest)? {
        let word = single(name, values)?;
        match name.text.as_str() {
            "seed" => sampling.seed = Some(whole(word, 0.0, 1e15)? as u64),
            "confidence" => sampling.confidence = between(word, 1.0 - 1e-9)?,
            "yield" => sampling.required = Some(between(word, 1.0 - 1e-9)?),
            "width" => sampling.width = Some(between(word, 1.0 - 1e-9)?),
            "stop" if word.text == "decided" => sampling.stops_when_decided = true,
            "stop" => {
                return Err(Diagnostic::error(BAD_VALUE, "only `stop=decided` exists", word.span));
            }
            _ => {
                let known = "`.samples` has seed, confidence, yield, width and stop";
                return Err(Diagnostic::error(BAD_STATEMENT, known, name.span));
            }
        }
    }
    Ok(sampling)
}

fn whole(word: &Word, least: f64, most: f64) -> Read<f64> {
    let value = number(word)?;
    if value.fract() == 0.0 && (least..=most).contains(&value) {
        return Ok(value);
    }
    let message = format!("expected a whole number from {least} to {most}");
    Err(Diagnostic::error(BAD_VALUE, message, word.span))
}

/// A share above 0, as `99%` or `0.99`.
fn between(word: &Word, most: f64) -> Read<f64> {
    let value = match share(word) {
        Some(share) => share,
        None => number(word)?,
    };
    if value > 0.0 && value <= most {
        return Ok(value);
    }
    let message = "expected a share above 0 % and below 100 %, such as `99%` or `0.99`";
    Err(Diagnostic::error(BAD_VALUE, message, word.span))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Sampling = Sampling {
        count: 1000,
        seed: None,
        confidence: 0.95,
        required: None,
        width: None,
        stops_when_decided: false,
    };

    #[test]
    fn looks_are_fixed_and_share_the_error() {
        assert_eq!(PLAIN.looks(), [1000]);
        assert_eq!(PLAIN.interval(990, 1000), Interval::of_share(990, 1000, 0.95));
        let early = Sampling { stops_when_decided: true, ..PLAIN };
        assert_eq!(early.looks(), [50, 75, 113, 170, 255, 383, 575, 863, 1000]);
        let error = 0.05 / 9.0;
        assert_eq!(early.interval(990, 1000), Interval::of_share(990, 1000, 1.0 - error));
        assert_eq!(Sampling { count: 20, ..early }.looks(), [20]);
    }

    #[test]
    fn a_yield_passes_only_when_its_interval_does() {
        let required = Sampling { required: Some(0.99), ..PLAIN };
        assert_eq!(required.verdict(1000, 1000), Verdict::Pass);
        assert_eq!(required.verdict(990, 1000), Verdict::Undecided);
        assert_eq!(required.verdict(970, 1000), Verdict::Miss);
        // Without a failure, 95 % need 368 samples.
        assert_eq!(required.verdict(367, 367), Verdict::Undecided);
        assert_eq!(required.verdict(368, 368), Verdict::Pass);
        assert_eq!(PLAIN.verdict(999, 1000), Verdict::Miss);
        assert_eq!(PLAIN.verdict(1000, 1000), Verdict::Pass);
    }

    #[test]
    fn reasons_to_stop() {
        let decided = Sampling { stops_when_decided: true, ..PLAIN };
        assert_eq!(decided.stop(50, 50), None);
        assert_eq!(decided.stop(49, 50), Some(Stop::Missed));
        let required = Sampling { required: Some(0.9), ..decided };
        assert_eq!(required.stop(49, 50), None);
        assert_eq!(required.stop(113, 113), Some(Stop::Reached));
        assert_eq!(required.stop(30, 50), Some(Stop::Missed));
        let narrow = Sampling { width: Some(0.1), ..PLAIN };
        assert_eq!(narrow.stop(25, 50), None);
        assert_eq!(narrow.stop(113, 113), Some(Stop::Narrow));
        // A narrow interval is asked for, so a yield that is high enough does not end the run.
        let both = Sampling { required: Some(0.5), width: Some(0.01), ..PLAIN };
        assert_eq!(both.stop(113, 113), None);
        assert_eq!(both.stop(10, 113), Some(Stop::Missed));
    }
}
