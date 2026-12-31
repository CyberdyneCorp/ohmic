//! Harmonics of a periodic waveform, as `.four` prints them.

use std::f64::consts::TAU;

use ohmic_results::{Signal, Table, interpolate};

/// How the harmonics are computed. The defaults are those of ngspice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FourierOptions {
    /// The highest harmonic; 1 is the fundamental.
    pub harmonics: usize,
    /// How many periods, counted from the end, are analysed together.
    pub periods: usize,
    /// Equally spaced points per period that the waveform is read at.
    pub points_per_period: usize,
}

/// Fewest time points in a period for each harmonic.
const LEAST_PER_HARMONIC: usize = 4;

/// How far a waveform may be from the straight line between two time points that lie farther apart
/// than that, as a share of its range. It is 0.002 for a sine with 36 points in a period.
const BEND: f64 = 1e-3;

impl Default for FourierOptions {
    fn default() -> Self {
        Self { harmonics: 9, periods: 1, points_per_period: 200 }
    }
}

/// One harmonic: `magnitude * sin(2 pi frequency (t - start) + phase)`, where
/// `start` is the beginning of the analysed periods.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Harmonic {
    /// Hertz.
    pub frequency: f64,
    /// The amplitude, in the unit of the waveform.
    pub magnitude: f64,
    /// Degrees, from -180 to 180.
    pub phase: f64,
}

/// The harmonics of one waveform.
#[derive(Clone, Debug, PartialEq)]
pub struct Fourier {
    /// The mean value.
    pub dc: f64,
    /// The harmonics from the fundamental up.
    pub harmonics: Vec<Harmonic>,
}

impl Fourier {
    /// The root sum of squares of the harmonics above the fundamental, in
    /// percent of the fundamental. `None` when there is no fundamental.
    #[must_use]
    pub fn total_harmonic_distortion(&self) -> Option<f64> {
        let (fundamental, rest) = self.harmonics.split_first()?;
        if fundamental.magnitude == 0.0 {
            return None;
        }
        let relative = |harmonic: &Harmonic| harmonic.magnitude / fundamental.magnitude;
        Some(100.0 * rest.iter().map(|h| relative(h).powi(2)).sum::<f64>().sqrt())
    }

    /// Each harmonic with its magnitude divided by that of the fundamental and
    /// the phase of the fundamental subtracted, as `.four` lists them. `None`
    /// when there is no fundamental.
    #[must_use]
    pub fn normalized(&self) -> Option<Vec<Harmonic>> {
        let first = self.harmonics.first().filter(|first| first.magnitude != 0.0)?;
        let normalize = |harmonic: &Harmonic| Harmonic {
            frequency: harmonic.frequency,
            magnitude: harmonic.magnitude / first.magnitude,
            phase: harmonic.phase - first.phase,
        };
        Some(self.harmonics.iter().map(normalize).collect())
    }
}

/// Says so if the harmonics of `signal` are those of the straight lines between its time points: there
/// are too few of them, or they lie too far apart in a part where the waveform bends.
#[must_use]
pub fn coarse(
    table: &Table,
    signal: &str,
    fundamental: f64,
    options: &FourierOptions,
) -> Option<String> {
    let signal = Signal::resolve(&table.info, signal).ok()?;
    let (time, values) = (table.scale()?, signal.values(table));
    let start = time.last()? - options.periods as f64 / fundamental;
    let first = time.partition_point(|time| *time <= start);
    let points = (time.len() - first) / options.periods.max(1);
    let least = LEAST_PER_HARMONIC.saturating_mul(options.harmonics);
    if points < least {
        return Some(format!(
            "a period of {fundamental} Hz has only {points} time points, too few for {} harmonics",
            options.harmonics
        ));
    }
    let first = first.saturating_sub(1);
    let gap = longest_bent(&time[first..], &values[first..], 1.0 / (least as f64 * fundamental))?;
    Some(format!(
        "the waveform bends between time points that are {gap:.3e} s apart, too far for {} harmonics \
         of {fundamental} Hz",
        options.harmonics
    ))
}

/// The longest distance of two time points, if it is above `least`, between which a waveform is not
/// a straight line. The change of its slope on both sides tells: beside a corner, only one has any.
fn longest_bent(time: &[f64], values: &[f64], least: f64) -> Option<f64> {
    let (low, high) = values
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), v| (low.min(*v), high.max(*v)));
    let slope = |i: usize| (values[i + 1] - values[i]) / (time[i + 1] - time[i]);
    let turn = |i: usize| 2.0 * (slope(i) - slope(i - 1)) / (time[i + 1] - time[i - 1]);
    (1..time.len().saturating_sub(2))
        .filter_map(|i| {
            let gap = time[i + 1] - time[i];
            let bend = turn(i).abs().min(turn(i + 1).abs()) * gap * gap / 8.0;
            (gap > least && bend > BEND * (high - low)).then_some(gap)
        })
        .reduce(f64::max)
}

/// Computes the harmonics of `signal` over the last periods of a transient
/// table. The error is a sentence.
pub fn fourier(
    table: &Table,
    signal: &str,
    fundamental: f64,
    options: &FourierOptions,
) -> Result<Fourier, String> {
    if !(fundamental.is_finite() && fundamental > 0.0) {
        return Err(format!("the fundamental frequency must be positive, not {fundamental}"));
    }
    let FourierOptions { harmonics, periods, points_per_period } = *options;
    if harmonics == 0 || periods == 0 || harmonics >= points_per_period.div_ceil(2) {
        return Err(format!(
            "{harmonics} harmonics over {periods} periods cannot be found from \
             {points_per_period} points per period"
        ));
    }
    let values = periodic_part(table, signal, fundamental, options)?;
    Ok(Fourier {
        dc: values.iter().sum::<f64>() / values.len() as f64,
        harmonics: (1..=harmonics)
            .map(|order| harmonic(&values, order, fundamental, periods))
            .collect(),
    })
}

/// Reads the last periods of the signal at equally spaced points.
fn periodic_part(
    table: &Table,
    signal: &str,
    fundamental: f64,
    options: &FourierOptions,
) -> Result<Vec<f64>, String> {
    if table.info.analysis != "tran" || table.info.complex {
        return Err(format!("the {} results are not a waveform over time", table.info.analysis));
    }
    let signal = Signal::resolve(&table.info, signal)?;
    let (time, values) = (table.scale().unwrap_or_default(), signal.values(table));
    let (Some(&first), Some(&last)) = (time.first(), time.last()) else {
        return Err("the results are empty".into());
    };
    let span = options.periods as f64 / fundamental;
    // A run of exactly this length can fall short by rounding.
    if last - first < span * (1.0 - 1e-9) {
        return Err(format!(
            "{} periods of {fundamental:e} Hz take {span:e} s, but the results cover {:e} s",
            options.periods,
            last - first
        ));
    }
    let count = options
        .periods
        .checked_mul(options.points_per_period)
        .ok_or("too many points are asked for")?;
    let at = |i: usize| (last - span + span * (i as f64 / count as f64)).clamp(first, last);
    (0..count)
        .map(|i| {
            interpolate(&time, &values, at(i))
                .filter(|value| value.is_finite())
                .ok_or_else(|| format!("`{}` has no value at {:e} s", signal.variable.name, at(i)))
        })
        .collect()
}

/// Correlates the samples with one sine and cosine.
fn harmonic(values: &[f64], order: usize, fundamental: f64, periods: usize) -> Harmonic {
    let count = values.len();
    let (mut sine, mut cosine) = (0.0, 0.0);
    let step = order * periods;
    for (i, value) in values.iter().enumerate() {
        // Reducing to one turn first keeps the angle accurate for late points.
        let turn = (step as u128 * i as u128 % count as u128) as f64 / count as f64;
        let (s, c) = (TAU * turn).sin_cos();
        sine += value * s;
        cosine += value * c;
    }
    let scale = 2.0 / count as f64;
    Harmonic {
        frequency: order as f64 * fundamental,
        magnitude: scale * sine.hypot(cosine),
        phase: cosine.atan2(sine).to_degrees(),
    }
}

#[cfg(test)]
#[path = "fourier_tests.rs"]
mod tests;
