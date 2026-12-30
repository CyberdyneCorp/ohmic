//! Noise around a periodic steady state: `.pnoise`.
//!
//! Noise moves the circuit only a little, so that it is linear in it, with
//! derivatives that change over the period. These mix every noise with the
//! harmonics of the fundamental: what reaches the output at one frequency comes
//! from all frequencies a whole number of fundamentals away. The generators
//! themselves are as strong as the bias makes them at each time.
//!
//! With two tones or transmission lines, `balance::noise` does the same by frequency.
//!
//! | Part | Module |
//! | --- | --- |
//! | Derivatives and generators along the period | `samples` |
//! | The transfer from any place and time to the output, and the phase | `adjoint` |
//! | The sum over generators and harmonics | `density` |
//! | Steps fine enough for the noise | `level` |
//! | The tables | `report` |

mod adjoint;
mod density;
mod level;
pub(crate) mod report;
mod samples;
#[cfg(test)]
mod tests;

use std::f64::consts::{PI, TAU};

use num_complex::Complex64;
use ohmic_base::{PeriodicFailure, SimError, SimResult, SimWarning, Unknown};
use ohmic_device::{
    BalanceRequest, Circuit, PeriodicNoiseRequest, PeriodicRequest, Tone, ToneNoiseRequest,
};
use ohmic_engine::toolkit::{frequencies, input_pattern, power_law_area};
use ohmic_results::{Progress, Run};

use self::density::Folding;
pub(crate) use self::level::Diffusion;
use self::level::{Levels, Task};
pub(crate) use self::samples::{Generator, sort, transfer};
use crate::balance::{self, harmonics_for};
use crate::progress::Stage;
use crate::settings::needs_balance;
use crate::shooting::{self, Steady};

/// Share of the progress that the steady state takes.
const STEADY: f64 = 0.5;
/// Flicker noise from closer to zero than this share of the fundamental counts as
/// coming from there, unless a smaller offset is asked for.
const SLOWEST: f64 = 1e-3;
/// A `reltol` below this only makes the steady state more accurate. No measurement
/// of noise tells the difference.
const FINEST: f64 = 1e-4;
/// The noise at the output may be this many times that of the phase, or less than
/// it by the same factor, without a warning.
const MOST_BESIDE_PHASE: f64 = 1.1;
/// Smallest squared gain used to refer noise to the input, as in `.noise`.
pub(crate) const SMALLEST_GAIN: f64 = 1e-20;

/// The noise around a periodic steady state.
#[derive(Clone, Debug, PartialEq)]
pub struct PeriodicNoise {
    /// The fundamental frequency.
    pub fundamental: f64,
    /// That of the second tone, if there is one.
    pub second: Option<f64>,
    /// Offsets from the harmonic asked for, in hertz.
    pub frequencies: Vec<f64>,
    /// Power density at the output in V²/Hz.
    pub output: Vec<f64>,
    /// The squared gain from the input, if there is one.
    pub gain: Option<Vec<f64>>,
    /// The elements that make noise, with the density of each at the output.
    pub elements: Vec<(String, Vec<f64>)>,
    /// The largest change of a density when all steps were halved, as a share.
    pub error: f64,
    /// Mean square of the noise over the frequencies, at the output and referred
    /// to the input, unless there is only one frequency.
    pub totals: Option<[f64; 2]>,
    /// What is known about the phase, if the circuit is an oscillator.
    pub phase: Option<Phase>,
}

/// The phase noise of an oscillator.
#[derive(Clone, Debug, PartialEq)]
pub struct Phase {
    /// Power in a bandwidth of 1 Hz at each offset, relative to that of the
    /// harmonic.
    pub relative: Vec<f64>,
    /// By how much the variance of the time shift grows per second, in seconds,
    /// from white noise alone.
    pub diffusion: f64,
    /// The peak amplitude of the harmonic at the output.
    pub amplitude: f64,
    /// The harmonic.
    pub harmonic: u32,
    /// The last offset up to which this is nearly all noise at the output, or 0
    /// if it is not at the first one.
    pub limit: f64,
}

impl Phase {
    /// The full width of the spectral line at half its height, in hertz.
    #[must_use]
    pub fn linewidth(&self, fundamental: f64) -> f64 {
        TAU * (f64::from(self.harmonic) * fundamental).powi(2) * self.diffusion
    }

    /// The standard deviation of the length of one period, in seconds.
    #[must_use]
    pub fn jitter(&self, fundamental: f64) -> f64 {
        (self.diffusion / fundamental).sqrt()
    }
}

/// Runs `.pnoise` and writes its tables: `pnoise` with the densities and
/// `pnoiseinfo` with single values.
pub(crate) fn run(
    circuit: &Circuit,
    request: &PeriodicNoiseRequest,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let found = if needs_balance(circuit) {
        run.observer.warning(&SimWarning::NotShooting);
        balance::noise::solve(circuit, &by_balance(request), run)?
    } else {
        solve(circuit, request, run)?
    };
    report::densities(circuit, &found, run)?;
    report::summary(circuit, &found, request.source.as_deref(), run)
}

/// The same request to harmonic balance, for circuits that only this takes.
fn by_balance(request: &PeriodicNoiseRequest) -> ToneNoiseRequest {
    let PeriodicRequest { frequency, observed, points, iterations, .. } = request.steady;
    let harmonics =
        harmonics_for(points, request.harmonic.max(request.input_harmonic.unsigned_abs()));
    ToneNoiseRequest {
        output: request.output,
        source: request.source.clone(),
        sweep: request.sweep,
        product: [request.harmonic as i32, 0],
        input_product: [request.input_harmonic, 0],
        steady: BalanceRequest {
            tones: vec![Tone { frequency, harmonics }],
            order: harmonics,
            points: Some(points),
            iterations,
            oscillator: request.oscillator.then_some(observed),
        },
    }
}

/// Finds the noise around the steady state of a driven circuit, or the phase noise
/// of an oscillator.
///
/// Reports progress to `run.observer` and writes nothing to `run.sink`.
pub fn solve(
    circuit: &Circuit,
    request: &PeriodicNoiseRequest,
    run: &mut Run<'_>,
) -> SimResult<PeriodicNoise> {
    check(circuit, request)?;
    let offsets = frequencies(&request.sweep)?;
    let input = request.source.as_ref().map(|source| input_pattern(circuit, source)).transpose()?;
    let (steady, cycle) = {
        let mut stage = Stage::new(&mut *run.observer, 0.0, STEADY);
        let mut inner = Run { sink: &mut *run.sink, observer: &mut stage, cancel: run.cancel };
        shooting::find(circuit, &request.steady, &mut inner)?
    };
    check_state(&steady, request)?;
    let mut output = vec![Complex64::ZERO; circuit.topology.unknowns.len()];
    output[request.output[0].index()] += 1.0;
    output[request.output[1].index()] -= 1.0;
    output.remove(0);
    let task = Task { output, input, request, fundamental: steady.orbit.frequency };
    let tolerance = circuit.options.reltol.max(FINEST);
    let mut levels = Levels::new(&cycle, task, tolerance, run.cancel)?;
    if let Some(unknown) = levels.jump.clone() {
        run.observer.warning(&SimWarning::Jump { unknown });
    }
    if request.oscillator {
        oscillator(&mut levels, &steady, offsets, run)
    } else {
        driven(&mut levels, offsets, run)
    }
}

fn check(circuit: &Circuit, request: &PeriodicNoiseRequest) -> SimResult<()> {
    check_output(circuit, request.output)?;
    if request.oscillator && (request.harmonic == 0 || request.source.is_some()) {
        let message = "phase noise lies around a harmonic from 1 on, and refers to no input";
        return Err(SimError::Request(message.to_owned()));
    }
    Ok(())
}

/// Whether there is a voltage between the output nodes.
pub(crate) fn check_output(circuit: &Circuit, output: [Unknown; 2]) -> SimResult<()> {
    let count = circuit.topology.unknowns.len();
    let message = if output.iter().any(|node| node.index() >= count) {
        "the noise output is not in the circuit"
    } else if output[0] == output[1] {
        "the noise output is measured between a node and itself"
    } else {
        return Ok(());
    };
    Err(SimError::Request(message.to_owned()))
}

/// Whether the steady state is of the kind asked for, and noise stays close to it.
fn check_state(steady: &Steady, request: &PeriodicNoiseRequest) -> SimResult<()> {
    Err(match (steady.orbit.autonomous, request.oscillator) {
        (true, false) => PeriodicFailure::NoSource,
        (false, true) => PeriodicFailure::SourceChanges,
        _ if steady.is_stable() == Some(false) => PeriodicFailure::Unstable,
        _ => return Ok(()),
    }
    .into())
}

fn driven(
    levels: &mut Levels<'_>,
    offsets: Vec<f64>,
    run: &mut Run<'_>,
) -> SimResult<PeriodicNoise> {
    let fundamental = levels.task.fundamental;
    let harmonic = levels.task.request.harmonic;
    let slowest = slowest(&offsets, [fundamental]);
    let has_input = levels.task.input.is_some();
    let (mut parts, mut gains, mut error) = (Vec::new(), Vec::new(), 0.0_f64);
    for (index, offset) in offsets.iter().enumerate() {
        let output = f64::from(harmonic) * fundamental + offset;
        let found = levels.response(&Folding { output, fundamental, harmonic, slowest })?;
        check_densities(&found.parts, &levels.names(), output)?;
        error = error.max(found.error);
        parts.push(found.parts);
        gains.push(found.gain.max(SMALLEST_GAIN));
        let share = (index + 1) as f64 / offsets.len() as f64;
        run.observer.progress(&Progress::Fraction(STEADY + (1.0 - STEADY) * share));
    }
    let names = levels.names();
    let parts = aligned(parts, names.len());
    let totals = (offsets.len() > 1).then(|| totals(&offsets, &parts, &gains));
    Ok(PeriodicNoise {
        fundamental,
        second: None,
        output: parts.iter().map(|parts| parts.iter().sum()).collect(),
        gain: has_input.then_some(gains),
        elements: by_element(&names, &parts),
        frequencies: offsets,
        error,
        totals,
        phase: None,
    })
}

fn oscillator(
    levels: &mut Levels<'_>,
    steady: &Steady,
    offsets: Vec<f64>,
    run: &mut Run<'_>,
) -> SimResult<PeriodicNoise> {
    let request = levels.task.request;
    let (fundamental, harmonic) = (levels.task.fundamental, request.harmonic);
    let spectrum = steady.orbit.harmonics(harmonic, run.cancel)?;
    let row = &spectrum.amplitudes[harmonic as usize];
    let amplitude = (row[request.output[0].index()] - row[request.output[1].index()]).norm();
    let diffusion = levels.phase(&offsets)?;
    let names = levels.names();
    let slowest = slowest(&offsets, [fundamental]);
    let total = |offset| levels.total(offset, slowest);
    phase_noise(
        Carrier { fundamental, harmonic, amplitude },
        (diffusion, &names),
        offsets,
        total,
        run,
    )
}

/// The harmonic of an oscillator that its phase noise lies around.
pub(crate) struct Carrier {
    pub(crate) fundamental: f64,
    pub(crate) harmonic: u32,
    /// The peak amplitude at the output.
    pub(crate) amplitude: f64,
}

/// The spectrum around a harmonic of an oscillator whose phase performs a random
/// walk (Demir, Mehrotra and Roychowdhury, 2000; Demir, ICCAD 1998, for noise that
/// is not white). `total` gives all noise at an offset, from equations that know
/// nothing about the width of the line.
pub(crate) fn phase_noise(
    carrier: Carrier,
    (found, names): (Diffusion, &[String]),
    offsets: Vec<f64>,
    total: impl FnMut(f64) -> SimResult<f64>,
    run: &mut Run<'_>,
) -> SimResult<PeriodicNoise> {
    let Carrier { fundamental, harmonic, amplitude } = carrier;
    let carrier = f64::from(harmonic) * fundamental;
    let power = 0.5 * amplitude * amplitude;
    let (mut parts, mut relative) = (Vec::<Vec<f64>>::new(), Vec::new());
    // What the phase would add if the line had no width.
    let mut sides = Vec::new();
    let mut is_wide = false;
    for (offset, diffusions) in offsets.iter().zip(&found.parts) {
        check_densities(diffusions, names, *offset)?;
        // The densities have one side, the diffusion counts both.
        let diffusion = 0.5 * diffusions.iter().sum::<f64>();
        let corner = PI * carrier * carrier * diffusion;
        let factor = carrier * carrier / (corner * corner + offset * offset);
        relative.push(factor * diffusion);
        sides.push(power * diffusion * (carrier / offset).powi(2));
        is_wide |= corner > *offset && diffusion > 2.0 * found.white;
        parts.push(diffusions.iter().map(|part| power * factor * 0.5 * part).collect());
    }
    if relative.iter().any(|value| !value.is_finite()) {
        return Err(PeriodicFailure::NoOffset.into());
    }
    if is_wide {
        run.observer.warning(&SimWarning::WideLine);
    }
    let limit = phase_limit(total, &offsets, &sides, found.drift * fundamental)?;
    if offsets.last().is_some_and(|last| limit < *last) {
        run.observer.warning(&SimWarning::BesidePhase);
    }
    run.observer.progress(&Progress::Fraction(1.0));
    Ok(PeriodicNoise {
        fundamental,
        second: None,
        output: parts.iter().map(|parts| parts.iter().sum()).collect(),
        gain: None,
        elements: by_element(names, &parts),
        frequencies: offsets,
        error: found.error,
        totals: None,
        phase: Some(Phase { relative, diffusion: found.white, amplitude, harmonic, limit }),
    })
}

/// The last offset up to which the phase noise in `sides` is nearly all there
/// is. The noise of amplitudes and of later stages takes over with the distance
/// from the harmonic, so that the end is found by bisection. It may also cancel
/// some of the phase noise, as both have the same origin.
///
/// The equations for driven circuits have all of it. Next to the harmonic they
/// give too little if they lose the phase at the rate `drift`, in 1/s.
fn phase_limit(
    mut total: impl FnMut(f64) -> SimResult<f64>,
    offsets: &[f64],
    sides: &[f64],
    drift: f64,
) -> SimResult<f64> {
    let mut differs = |at: usize| match total(offsets[at]) {
        Ok(total) => {
            let is_clear = TAU * offsets[at] > 10.0 * drift;
            let is_less = is_clear && MOST_BESIDE_PHASE * total < sides[at];
            Ok(is_less || total > MOST_BESIDE_PHASE * sides[at])
        }
        Err(SimError::Cancelled) => Err(SimError::Cancelled),
        // Too close to the harmonic for these equations.
        Err(_) => Ok(false),
    };
    let Some(last) = offsets.len().checked_sub(1) else { return Ok(0.0) };
    if !differs(last)? {
        return Ok(offsets[last]);
    }
    let (mut within, mut beyond) = (0, last);
    while within < beyond {
        let middle = usize::midpoint(within, beyond);
        if differs(middle)? { beyond = middle } else { within = middle + 1 }
    }
    Ok(beyond.checked_sub(1).map_or(0.0, |at| offsets[at]))
}

/// The frequency below which flicker noise does not grow further: that of the
/// first offset, or less if this is far from the harmonic.
pub(crate) fn slowest(offsets: &[f64], tones: impl IntoIterator<Item = f64>) -> f64 {
    let tones = tones.into_iter().map(|tone| SLOWEST * tone);
    offsets.iter().copied().chain(tones).fold(f64::INFINITY, f64::min)
}

pub(crate) fn check_densities(parts: &[f64], names: &[String], frequency: f64) -> SimResult<()> {
    // The sum over harmonics may be a little below zero where currents cancel.
    let Some(at) = parts.iter().position(|part| !part.is_finite()) else { return Ok(()) };
    Err(SimError::Request(format!(
        "the noise density of `{}` at {frequency} Hz is {}",
        names[at / 2],
        parts[at]
    )))
}

/// Later steps may show generators that earlier ones did not. They are the last
/// ones.
fn aligned(mut parts: Vec<Vec<f64>>, generators: usize) -> Vec<Vec<f64>> {
    parts.iter_mut().for_each(|parts| parts.resize(2 * generators, 0.0));
    parts
}

/// The power at the output and referred to the input over the frequencies.
pub(crate) fn totals(offsets: &[f64], parts: &[Vec<f64>], gains: &[f64]) -> [f64; 2] {
    let mut sums = [0.0; 2];
    for (at, pair) in offsets.windows(2).enumerate() {
        for (before, after) in parts[at].iter().zip(&parts[at + 1]) {
            sums[0] += power_law_area([pair[0], *before], [pair[1], *after]);
            let (before, after) = (before / gains[at], after / gains[at + 1]);
            sums[1] += power_law_area([pair[0], before], [pair[1], after]);
        }
    }
    sums
}

/// Adds up the generators of each element, whose name comes before the last dot.
pub(crate) fn by_element(names: &[String], parts: &[Vec<f64>]) -> Vec<(String, Vec<f64>)> {
    let mut elements: Vec<(String, Vec<f64>)> = Vec::new();
    for (at, name) in names.iter().enumerate() {
        let element = name.rsplit_once('.').map_or(name.as_str(), |(element, _)| element);
        let place = elements.iter().position(|(known, _)| known == element).unwrap_or_else(|| {
            elements.push((element.to_owned(), vec![0.0; parts.len()]));
            elements.len() - 1
        });
        for (sum, parts) in elements[place].1.iter_mut().zip(parts) {
            *sum += parts[2 * at] + parts[2 * at + 1];
        }
    }
    elements
}
