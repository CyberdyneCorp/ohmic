//! The steady state by brute force: a transient analysis that runs until the
//! circuit has settled, with short steps.

use std::f64::consts::TAU;

use num_complex::Complex64;
use ohmic_base::CancelToken;
use ohmic_device::{AnalysisSpec, Circuit};
use ohmic_engine::toolkit::{self, TimeRange};
use ohmic_results::{MemorySink, Run, Silent};

use super::{Case, probed, unknown};

/// Periods over which the frequency of an oscillator is measured.
const COUNTED: usize = 20;

/// What the transient shows at its end.
pub struct Settled {
    /// The fundamental frequency.
    pub frequency: f64,
    /// For each signal asked for, the amplitudes from the constant part on.
    pub signals: Vec<Vec<Complex64>>,
}

/// Settles for the time that the `.pss` statement of the case gives, then
/// measures the last period, in `steps` steps or more, up to harmonic `highest`.
/// A case of two tones takes the frequency and the time to settle from `common`.
pub fn settle(
    case: &Case,
    signals: &[&str],
    steps: u32,
    highest: u32,
    common: Option<(f64, f64)>,
) -> Settled {
    let (circuit, analyses) = case.compile_with(".options reltol=1e-6 vntol=1e-9 abstol=1e-13");
    let request = analyses.iter().find_map(|spec| match spec {
        AnalysisSpec::PeriodicSteadyState(request) => Some(request),
        _ => None,
    });
    let (frequency, time, uic, observed) = match (request, common) {
        (_, Some((frequency, time))) => (frequency, time, false, None),
        (Some(r), None) => (r.frequency, r.settle, r.uic, Some(probed(r.observed))),
        _ => panic!("{} has no `.pss` statement", case.name),
    };
    let observed = observed.filter(|_| case.is_oscillator());
    let kept = if observed.is_some() { COUNTED + 4 } else { 1 };
    // A whole number of periods, so that the last one ends where one does.
    let first = (time * frequency).ceil();
    let window = [first / frequency, (first + kept as f64) / frequency];
    let step = 1.0 / frequency / f64::from(steps);
    let range = TimeRange {
        step,
        stop: window[1],
        // One step early, so that the start can be interpolated.
        start: window[0] - 2.0 * step,
        max_step: Some(step),
        uic,
    };
    let columns = waveforms(&circuit, &range);
    let times = &columns[0];
    let (start, frequency) = match observed {
        None => (window[0], frequency),
        Some(row) => {
            let crossings = crossings(times, &columns[row]);
            let last = crossings.len() - 1;
            let span = crossings[last] - crossings[last - COUNTED];
            (crossings[last - 1], COUNTED as f64 / span)
        }
    };
    let amplitudes = |signal: &&str| {
        let values = &columns[unknown(&circuit, signal)];
        (0..=highest).map(|k| amplitude(times, values, start, frequency, k)).collect()
    };
    let mut signals: Vec<Vec<Complex64>> = signals.iter().map(amplitudes).collect();
    if let Some(row) = observed {
        let phase = amplitude(times, &columns[row], start, frequency, 1).arg();
        for signal in &mut signals {
            for (value, k) in signal.iter_mut().zip(0..) {
                *value *= Complex64::cis(-phase * f64::from(k));
            }
        }
    }
    Settled { frequency, signals }
}

/// The time, then every unknown but ground.
fn waveforms(circuit: &Circuit, range: &TimeRange) -> Vec<Vec<f64>> {
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    toolkit::transient(circuit, range, &mut run).unwrap();
    sink.into_tables().remove(0).columns
}

/// Times at which a wave rises through the middle of its range.
fn crossings(times: &[f64], values: &[f64]) -> Vec<f64> {
    let least = values.iter().copied().fold(f64::INFINITY, f64::min);
    let most = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let middle = 0.5 * (least + most);
    let points: Vec<(f64, f64)> =
        times.iter().copied().zip(values.iter().map(|value| value - middle)).collect();
    let rises = points.windows(2).filter(|pair| pair[0].1 < 0.0 && pair[1].1 >= 0.0);
    rises.map(|pair| pair[0].0 - pair[0].1 * slope(pair[0], pair[1]).recip()).collect()
}

fn slope(a: (f64, f64), b: (f64, f64)) -> f64 {
    (b.1 - a.1) / (b.0 - a.0)
}

/// The amplitude of harmonic `k` over the period from `start`, in which the
/// wave consists of straight lines.
fn amplitude(times: &[f64], values: &[f64], start: f64, frequency: f64, k: u32) -> Complex64 {
    let end = start + 1.0 / frequency;
    let mut sum = Complex64::ZERO;
    for at in 1..times.len() {
        let (a, b) = ((times[at - 1], values[at - 1]), (times[at], values[at]));
        let (from, to) = (a.0.max(start), b.0.min(end));
        if from >= to {
            continue;
        }
        let value = |time: f64| a.1 + slope(a, b) * (time - a.0);
        let turned = |time: f64| {
            value(time) * Complex64::cis(-TAU * f64::from(k) * (frequency * time).fract())
        };
        // Simpson's rule: the error of the straight lines is far larger.
        sum += (turned(from) + 4.0 * turned(0.5 * (from + to)) + turned(to)) * ((to - from) / 6.0);
    }
    sum * frequency * if k == 0 { 1.0 } else { 2.0 }
}
