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

impl FourierOptions {
    /// The time points in each of the last periods, if there are so few that the harmonics are
    /// those of the straight lines between them.
    #[must_use]
    pub fn too_few_points(&self, time: &[f64], fundamental: f64) -> Option<usize> {
        let start = time.last()? - self.periods as f64 / fundamental;
        let points = time.iter().filter(|time| **time > start).count() / self.periods.max(1);
        (points < LEAST_PER_HARMONIC.saturating_mul(self.harmonics)).then_some(points)
    }
}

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
