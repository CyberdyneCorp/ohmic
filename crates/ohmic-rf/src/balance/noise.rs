//! Noise around a steady state by harmonic balance: `.pnoise` with `f2` or `harmonics`, and with
//! transmission lines.
//!
//! The derivatives of the circuit along the steady state mix a small signal with
//! every product `k = [a, b]` of the tones, so that noise from the frequencies
//! `f + a f1 + b f2` reaches the output at `f`. With the coefficients `G(k)` and
//! `C(k)` of the derivatives, small signals `X(k)` at these frequencies follow
//!
//! ```text
//! sum over l of (G(k - l) + j w(k) C(k - l)) X(l) = -I(k),   w(k) = 2 pi (f + a f1 + b f2)
//! ```
//!
//! The transposed equations give the transfer `P(k)` from everywhere to the
//! output with one solution, and `p(t) = sum of P(k) e^(-j 2 pi (a f1 + b f2) t)`
//! is the same by time, as in `density` for one tone. The matrix is that of
//! S. A. Maas, "Nonlinear Microwave and RF Circuits", 2nd ed., 2003, and the
//! transposed one follows Rizzoli, Mastri and Masotti, "General noise analysis of
//! nonlinear microwave circuits by the piecewise harmonic-balance technique",
//! IEEE Trans. MTT 42, 1994. Transmission lines add to the entries at `k = l`, and the noise of
//! their losses is added at each product with its density there.
//!
//! In an oscillator the transfer to the rate at which it shifts in time takes the place of that to
//! the output, and the sum over the products is the diffusion that `noise::phase_noise` needs.

mod conversion;

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimError, SimResult, SimWarning, Unknown};
use ohmic_device::{BalanceRequest, Circuit, NoiseSource, Tone, ToneNoiseRequest};
use ohmic_engine::toolkit::{
    Evaluator, Surroundings, frequencies, input_pattern, linear_noise, noise_beside_lines,
};
use ohmic_results::{Progress, Run};
use rayon::prelude::*;

use self::conversion::Conversion;
use super::Prepared;
use super::linear::{Harmonics, Linearised};
use super::newton::State;
use super::transform::Transform;
use crate::circuit::Sample;
use crate::noise::{
    Carrier, Diffusion, Generator, PeriodicNoise, SMALLEST_GAIN, by_element, check_densities,
    check_output, phase_noise, report, slowest, sort, totals, transfer,
};
use crate::progress::Stage;
use crate::spectrum::{Grid, Product};

/// Share of the progress that the steady state takes.
const STEADY: f64 = 0.5;
/// Entries of the matrices that are factored at the same time.
const TOGETHER: usize = 4_000_000;
/// A change of the noise by more harmonics that the user should know of.
const POOR: f64 = 0.01;

/// Runs `.pnoise` by harmonic balance and writes the tables that it makes with one.
pub(crate) fn run(
    circuit: &Circuit,
    request: &ToneNoiseRequest,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let found = solve(circuit, request, run)?;
    report::densities(circuit, &found, run)?;
    report::summary(circuit, &found, request.source.as_deref(), run)
}

/// Finds the noise around the steady state of a circuit with one tone or two, or the phase noise of
/// an oscillator.
///
/// Reports progress to `run.observer` and writes nothing to `run.sink`.
pub fn solve(
    circuit: &Circuit,
    request: &ToneNoiseRequest,
    run: &mut Run<'_>,
) -> SimResult<PeriodicNoise> {
    check_output(circuit, request.output)?;
    let is_oscillator = request.steady.oscillator.is_some();
    if is_oscillator && (request.product[0] <= 0 || request.source.is_some()) {
        let message = "phase noise lies around a harmonic from 1 on, and refers to no input";
        return Err(SimError::Request(message.to_owned()));
    }
    let offsets = frequencies(&request.sweep)?;
    let input = request.source.as_ref().map(|source| input_pattern(circuit, source)).transpose()?;
    let (prepared, state) = {
        let mut stage = Stage::new(&mut *run.observer, 0.0, STEADY);
        let mut inner = Run { sink: &mut *run.sink, observer: &mut stage, cancel: run.cancel };
        let mut prepared = Prepared::new(circuit, &request.steady, &mut inner)?;
        let (state, _) = prepared.solve(&request.steady, &mut inner)?;
        (prepared, state)
    };
    let (samples, generators) = small_signals(&prepared, &state, run.cancel)?;
    let slowest = slowest(&offsets, prepared.grid.tones());
    let scene = Scene { prepared: &prepared, request, input, generators: &generators, slowest };
    let folding = Folding::new(&scene, &samples, prepared.grid.clone())?;
    if is_oscillator {
        oscillator(&folding, &samples, &state, offsets, run)
    } else {
        driven(&folding, &samples, offsets, run)
    }
}

fn driven(
    folding: &Folding<'_>,
    samples: &[Sample],
    offsets: Vec<f64>,
    run: &mut Run<'_>,
) -> SimResult<PeriodicNoise> {
    let scene = folding.scene;
    let (grid, product) = (&scene.prepared.grid, scene.request.product);
    let (mut parts, mut gains) = (Vec::new(), Vec::new());
    for group in offsets.chunks(folding.together()) {
        run.cancel.check()?;
        let found: Vec<SimResult<Density>> =
            group.par_iter().map(|&offset| folding.density(offset)).collect();
        for found in found {
            let found = found?;
            parts.push(found.parts);
            gains.push(found.gain.max(SMALLEST_GAIN));
        }
        let share = parts.len() as f64 / offsets.len() as f64;
        run.observer.progress(&Progress::Fraction(STEADY + (1.0 - STEADY) * share));
    }
    let names = scene.names();
    for (parts, offset) in parts.iter().zip(&offsets) {
        check_densities(parts, &names, grid.frequency(product) + offset)?;
    }
    let ends = [0, offsets.len() - 1].map(|at| (offsets[at], parts[at].iter().sum::<f64>()));
    let error =
        scene.error(samples, ends, run.cancel, |folding, offset| folding.density(offset))?;
    if error > POOR {
        run.observer.warning(&too_few_harmonics());
    }
    let mut tones = grid.tones();
    Ok(PeriodicNoise {
        fundamental: tones.next().unwrap_or(f64::NAN),
        second: tones.next(),
        output: parts.iter().map(|parts| parts.iter().sum()).collect(),
        elements: by_element(&names, &parts),
        totals: (offsets.len() > 1).then(|| totals(&offsets, &parts, &gains)),
        gain: scene.input.is_some().then_some(gains),
        frequencies: offsets,
        error,
        phase: None,
    })
}

/// The phase noise of an oscillator with the solution `state`.
fn oscillator(
    folding: &Folding<'_>,
    samples: &[Sample],
    state: &State,
    offsets: Vec<f64>,
    run: &mut Run<'_>,
) -> SimResult<PeriodicNoise> {
    let scene = folding.scene;
    let fundamental = state.frequency;
    let (transfer, drift) = folding.phase(state)?;
    let parts: Vec<Vec<f64>> =
        offsets.iter().map(|&offset| folding.folded(&transfer, offset)).collect();
    let total = |parts: &Vec<f64>| parts.iter().sum::<f64>();
    let ends = [0, offsets.len() - 1].map(|at| (offsets[at], total(&parts[at])));
    let shift = |folding: &Folding<'_>, offset: f64| {
        let parts = folding.folded(&folding.phase(state)?.0, offset);
        Ok(Density { parts, gain: 0.0 })
    };
    let error = scene.error(samples, ends, run.cancel, shift)?;
    if error > POOR {
        run.observer.warning(&too_few_harmonics());
    }
    let white = 0.5 * parts[0].iter().step_by(2).sum::<f64>();
    let diffusion = Diffusion { parts, white, error, drift: drift / fundamental };
    let request = scene.request;
    let size = folding.transform.components();
    let at = 2 * request.product[0] as usize - 1;
    let amplitude = |node: Unknown| match node.index() {
        0 => Complex64::ZERO,
        row => {
            let own = &state.components[(row - 1) * size + at..];
            Complex64::new(own[0], own[1])
        }
    };
    let amplitude = (amplitude(request.output[0]) - amplitude(request.output[1])).norm();
    let carrier = Carrier { fundamental, harmonic: request.product[0].unsigned_abs(), amplitude };
    let total = |offset| Ok(folding.density(offset)?.parts.iter().sum());
    phase_noise(carrier, (diffusion, &scene.names()), offsets, total, run)
}

fn too_few_harmonics() -> SimWarning {
    let lack = ohmic_base::Lack::Harmonics;
    SimWarning::Balance { unknown: "onoise_spectrum".to_owned(), lack }
}

/// The derivatives for small signals and the noise generators at every time.
fn small_signals(
    prepared: &Prepared,
    state: &State,
    cancel: &CancelToken,
) -> SimResult<(Vec<Sample>, Vec<Generator>)> {
    let circuit = prepared.circuit.circuit();
    let matrix = prepared.circuit.matrix();
    // The devices that do not depend on time, and those that follow each tone.
    let with = |batches: &[_]| Circuit { batches: batches.to_vec(), ..circuit.clone() };
    let steady = with(prepared.circuit.steady());
    let driven: Vec<Circuit> =
        prepared.circuit.driven().iter().map(|batches| with(batches)).collect();
    let mut evaluator = Evaluator::new(&circuit.topology);
    let mut part = vec![0.0; matrix.pattern().entry_count()];
    let (mut samples, mut lists) = (Vec::new(), Vec::new());
    for (instant, point) in prepared.grid.instants().iter().zip(&state.points) {
        cancel.check()?;
        let mut sample = Sample {
            conductances: vec![0.0; part.len()],
            capacitances: vec![0.0; part.len()],
            ..Sample::default()
        };
        let mut list: Vec<NoiseSource> = Vec::new();
        let parts = std::iter::once((&steady, instant[0])).chain(driven.iter().zip(*instant));
        for (circuit, time) in parts {
            let around = Surroundings::new(circuit, time);
            evaluator.linearise(circuit, &around, point);
            evaluator.check_finite(&circuit.topology)?;
            let (g, c) = (evaluator.conductances(), evaluator.capacitances());
            for (values, sums) in [(g, &mut sample.conductances), (c, &mut sample.capacitances)] {
                matrix.assemble(values, c, 0.0, &mut part);
                sums.iter_mut().zip(&part).for_each(|(sum, value)| *sum += value);
            }
            list.extend(noise_beside_lines(circuit, &around, point)?);
        }
        samples.push(sample);
        lists.push(list);
    }
    Ok((samples, sort(lists)))
}

/// What does not depend on the products that are kept.
struct Scene<'a> {
    prepared: &'a Prepared,
    request: &'a ToneNoiseRequest,
    /// The equations that the input enters.
    input: Option<Vec<(usize, f64)>>,
    generators: &'a [Generator],
    /// Flicker noise from below this frequency counts as coming from there.
    slowest: f64,
}

impl Scene<'_> {
    /// Element and mechanism of every generator, those of transmission lines last.
    fn names(&self) -> Vec<String> {
        let own = self.generators.iter().map(|generator| generator.name.clone());
        own.chain(self.line_noise(1.0).into_iter().map(|source| source.name)).collect()
    }

    /// The noise of lossy transmission lines at a frequency.
    fn line_noise(&self, frequency: f64) -> Vec<NoiseSource> {
        let circuit = &self.prepared.circuit;
        linear_noise(circuit.circuit(), circuit.near(), frequency)
    }

    /// By how much the noise at some offsets changes when half as many harmonics
    /// again convert it, which the steady state does not have. `NaN` if this
    /// takes too much memory or the times are too few to tell.
    fn error(
        &self,
        samples: &[Sample],
        known: [(f64, f64); 2],
        cancel: &CancelToken,
        density: impl Fn(&Folding<'_>, f64) -> SimResult<Density>,
    ) -> SimResult<f64> {
        let BalanceRequest { tones, order, .. } = &self.request.steady;
        let counts = self.prepared.grid.counts();
        let more = |tone: &Tone, count: usize| {
            let most = (count.saturating_sub(1) / 2) as u32;
            Tone { harmonics: (tone.harmonics + tone.harmonics.div_ceil(2)).min(most), ..*tone }
        };
        let wider: Vec<Tone> = tones.iter().zip(counts).map(|(tone, n)| more(tone, n)).collect();
        if wider == *tones {
            return Ok(f64::NAN);
        }
        let grid = self.prepared.grid.with_products(&wider, order + order.div_ceil(2));
        let Ok(folding) = Folding::new(self, samples, grid) else { return Ok(f64::NAN) };
        let mut error = 0.0_f64;
        for (offset, total) in known {
            cancel.check()?;
            let wide: f64 = density(&folding, offset)?.parts.iter().sum();
            if wide > 0.0 {
                error = error.max((total / wide - 1.0).abs());
            }
        }
        Ok(error)
    }
}

/// The output noise at one frequency.
struct Density {
    /// White and flicker noise of each generator in V²/Hz.
    parts: Vec<f64>,
    /// The squared gain from the input.
    gain: f64,
}

/// The way of noise from all products to the output.
struct Folding<'a> {
    scene: &'a Scene<'a>,
    grid: Grid,
    transform: Transform,
    conversion: Conversion<'a>,
}

impl<'a> Folding<'a> {
    fn new(scene: &'a Scene<'a>, samples: &[Sample], grid: Grid) -> SimResult<Self> {
        let circuit = &scene.prepared.circuit;
        let harmonics = Harmonics::new(&grid, &circuit.circuit().topology);
        let mut linearised = Linearised::new(circuit, harmonics);
        linearised.load(samples);
        let conversion = Conversion::new(circuit, &linearised, &grid)?;
        let transform = linearised.harmonics.transform;
        Ok(Self { scene, conversion, transform, grid })
    }

    /// How many offsets to solve side by side.
    fn together(&self) -> usize {
        let fit = TOGETHER / self.conversion.entry_count().max(1);
        fit.clamp(1, 2 * rayon::current_num_threads().max(1))
    }

    fn density(&self, offset: f64) -> SimResult<Density> {
        let request = self.scene.request;
        let adjoint = self.conversion.adjoint(offset, request.output, request.product)?;
        let gain = self.scene.input.as_ref().map_or(0.0, |input| {
            let at = |row| self.conversion.place(row, request.input_product);
            let sum: Complex64 =
                input.iter().filter_map(|&(row, value)| Some(adjoint[at(row - 1)?] * value)).sum();
            sum.norm_sqr()
        });
        Ok(Density { parts: self.folded(&adjoint, offset), gain })
    }

    /// The transfer to the shift of an oscillation, and how fast the equations lose this.
    fn phase(&self, state: &State) -> SimResult<(Vec<Complex64>, f64)> {
        let own = self.scene.prepared.grid.products().len();
        let size = 2 * own - 1;
        let products = self.conversion.products();
        // The derivative by time, for products of both signs. Those that the state lacks are zero.
        let moved = |signal: &[f64]| -> Vec<Complex64> {
            let of_product = |&[k, _]: &Product| {
                let at = k.unsigned_abs() as usize;
                if at == 0 || at >= own {
                    return Complex64::ZERO;
                }
                let omega = std::f64::consts::TAU * state.frequency * f64::from(k);
                let half = 0.5 * Complex64::new(signal[2 * at - 1], signal[2 * at]);
                Complex64::I * omega * if k > 0 { half } else { half.conj() }
            };
            products.iter().map(of_product).collect()
        };
        let motion: Vec<Complex64> = state.components.chunks_exact(size).flat_map(moved).collect();
        self.conversion.phase(&motion)
    }

    /// The densities that all generators have after a transfer, white and flicker noise of each.
    fn folded(&self, adjoint: &[Complex64], offset: f64) -> Vec<f64> {
        let course = self.course(adjoint);
        let mut parts = Vec::with_capacity(2 * self.scene.generators.len());
        for generator in self.scene.generators {
            let path = |at: usize, [from, to]: [Unknown; 2]| transfer(&course[at], [from, to]);
            let mut white = self.white(generator, path);
            if generator.at.iter().flatten().any(|source| source.induced.is_some()) {
                white += self.induced(generator, path, offset);
            }
            parts.push(white);
            parts.push(self.flicker(generator, path, offset));
        }
        parts.extend(self.line_noise(adjoint, offset).into_iter().flat_map(|part| [part, 0.0]));
        parts
    }

    /// The noise of lossy transmission lines from all products that are kept. No two of them are
    /// related, as nothing changes a line over time.
    fn line_noise(&self, adjoint: &[Complex64], offset: f64) -> Vec<f64> {
        let mut sums = Vec::new();
        let products = self.conversion.products();
        for (at, &product) in products.iter().enumerate() {
            let frequency = (offset + self.grid.frequency(product)).abs().max(self.scene.slowest);
            let sources = self.scene.line_noise(frequency);
            sums.resize(sources.len(), 0.0);
            let value = |node: Unknown| match node.index() {
                0 => Complex64::ZERO,
                row => adjoint[(row - 1) * products.len() + at],
            };
            for (sum, source) in sums.iter_mut().zip(&sources) {
                *sum += (value(source.from) - value(source.to)).norm_sqr() * source.white;
            }
        }
        sums
    }

    /// The transfer from every unknown but ground at every time.
    fn course(&self, adjoint: &[Complex64]) -> Vec<Vec<Complex64>> {
        let (size, times) = (self.transform.components(), self.transform.times());
        let unknowns = adjoint.len() / size;
        // The real and the imaginary part are signals of their own. A pair of
        // products `a` at `k` and `b` at `-k` makes `(a + b) cos + j (b - a) sin`.
        let mut components = vec![0.0; 2 * adjoint.len()];
        for (own, parts) in adjoint.chunks_exact(size).zip(components.chunks_exact_mut(2 * size)) {
            let (re, im) = parts.split_at_mut(size);
            (re[0], im[0]) = (own[0].re, own[0].im);
            for at in (1..size).step_by(2) {
                let (sum, difference) = (own[at] + own[at + 1], own[at + 1] - own[at]);
                (re[at], re[at + 1]) = (sum.re, difference.im);
                (im[at], im[at + 1]) = (sum.im, -difference.re);
            }
        }
        let mut values = vec![0.0; 2 * unknowns * times];
        self.transform.synthesise(&components, &mut values);
        let value = |unknown: usize, at: usize| {
            let first = 2 * unknown * times + at;
            Complex64::new(values[first], values[first + times])
        };
        (0..times).map(|at| (0..unknowns).map(|unknown| value(unknown, at)).collect()).collect()
    }

    /// The sum over all products is a mean over time, which leaves out nothing.
    fn white(&self, generator: &Generator, path: impl Fn(usize, [Unknown; 2]) -> Complex64) -> f64 {
        let sources = generator.at.iter().enumerate();
        let sum: f64 = sources
            .filter_map(|(at, source)| Some((at, source.as_ref()?)))
            .map(|(at, source)| path(at, [source.from, source.to]).norm_sqr() * source.white)
            .sum();
        sum / self.transform.times() as f64
    }

    /// Noise whose density falls with the frequency, over all products that the
    /// times can tell apart.
    fn flicker(
        &self,
        generator: &Generator,
        path: impl Fn(usize, [Unknown; 2]) -> Complex64,
        offset: f64,
    ) -> f64 {
        let times = self.transform.times();
        // Nearly always one exponent, with the real and the imaginary part of the
        // path times the strength.
        let mut groups: Vec<(f64, Vec<f64>)> = Vec::new();
        for (at, source) in generator.at.iter().enumerate() {
            let Some(source) = source.as_ref().filter(|source| source.flicker != 0.0) else {
                continue;
            };
            let known = groups.iter().position(|(exponent, _)| *exponent == source.exponent);
            let group = known.unwrap_or_else(|| {
                groups.push((source.exponent, vec![0.0; 2 * times]));
                groups.len() - 1
            });
            let value = path(at, [source.from, source.to]) * source.flicker.sqrt();
            groups[group].1[at] = value.re;
            groups[group].1[times + at] = value.im;
        }
        if groups.is_empty() {
            return 0.0;
        }
        for (_, values) in &mut groups {
            let coefficients = self.transform.coefficients(values);
            let (re, im) = coefficients.split_at(times);
            let sums = re.iter().zip(im).map(|(re, im)| re + Complex64::I * im);
            *values = sums.flat_map(|sum| [sum.re, sum.im]).collect();
        }
        let term = |product: Product| {
            let frequency = (offset + self.grid.frequency(product)).abs().max(self.scene.slowest);
            let at = 2 * self.transform.place(product.map(|factor| -factor));
            let part = |(exponent, values): &(f64, Vec<f64>)| {
                Complex64::new(values[at], values[at + 1]) * frequency.powf(-0.5 * exponent)
            };
            groups.iter().map(part).sum::<Complex64>().norm_sqr()
        };
        self.grid.all_products().map(term).sum()
    }

    /// What the induced currents of a generator add to its white noise, over the
    /// products that are kept.
    fn induced(
        &self,
        generator: &Generator,
        path: impl Fn(usize, [Unknown; 2]) -> Complex64,
        offset: f64,
    ) -> f64 {
        let sources = generator.at.iter().enumerate();
        let rows: Vec<_> = sources
            .filter_map(|(at, source)| {
                let source = source.as_ref()?;
                let own = path(at, [source.from, source.to]) * source.white.sqrt();
                let (other, delay) =
                    source.induced.as_ref().map_or((Complex64::ZERO, 0.0), |one| {
                        let paths = one.paths().map(|(ends, share)| path(at, ends) * share);
                        ((paths[0] + paths[1]) * one.white.sqrt(), one.delay)
                    });
                Some((at, own, other, delay))
            })
            .collect();
        let scale = 1.0 / self.transform.times() as f64;
        let term = |&product: &Product| {
            let omega = std::f64::consts::TAU * (offset + self.grid.frequency(product));
            let (mut own, mut both) = (Complex64::ZERO, Complex64::ZERO);
            for &(at, direct, other, delay) in &rows {
                let turn = omega * delay;
                let share = Complex64::new(0.0, turn / turn.hypot(1.0));
                let back = self.grid.turn(product, at).conj() * scale;
                own += direct * back;
                both += (direct + other * share) * back;
            }
            both.norm_sqr() - own.norm_sqr()
        };
        self.conversion.products().iter().map(term).sum()
    }
}
