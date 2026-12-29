//! Noise analysis by the adjoint method.
//!
//! One transposed solve gives the transfer from every pair of nodes to the
//! output, so that its cost does not depend on the number of noise sources.

mod shares;

use std::f64::consts::TAU;
use std::num::NonZeroU32;

use num_complex::Complex64;
use ohmic_base::{SimError, SimResult, Unknown};
use ohmic_device::{Circuit, DeviceBatch, FrequencySweep, NoiseSource};
use ohmic_results::raw::INTEGRATED_NOISE;
use ohmic_results::{Quantity, Run, TableInfo};

use crate::ac::Linearised;
use crate::evaluate::{Conditions, Evaluation, Solution};
use crate::frequency;
use crate::output::{self, RowWriter};
use shares::Shares;

/// Smallest squared gain used to refer noise to the input, as in ngspice. It
/// keeps the result finite where the input does not reach the output.
const SMALLEST_GAIN: f64 = 1e-20;

/// Runs `.noise`. The first table holds the densities and the second, unless
/// there is only one frequency, the totals over the sweep. With `summary` they
/// also have what each element adds, and the first has every so many frequencies.
pub(crate) fn run(
    circuit: &Circuit,
    output: [Unknown; 2],
    source: &str,
    sweep: &FrequencySweep,
    summary: Option<NonZeroU32>,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let frequencies = frequencies(sweep)?;
    check_output(circuit, output)?;
    let input = input_pattern(circuit, source)?;
    let mut linearised = Linearised::new(circuit, run.observer, run.cancel)?;
    let mut generators = Generators::new(&linearised);
    let shares = match summary {
        Some(_) => Shares::new(generators.at(&linearised, frequencies[0])),
        None => Shares::default(),
    };
    let interval = summary.map_or(1, |every| every.get() as usize);

    let mut variables = vec![
        output::scale("frequency", Quantity::Frequency),
        output::scale("onoise_spectrum", Quantity::NoiseDensity),
        output::scale("inoise_spectrum", Quantity::NoiseDensity),
    ];
    variables.extend(shares.variables("onoise", Quantity::NoiseDensity));
    run.sink.begin(&TableInfo {
        analysis: "noise",
        title: circuit.title.clone(),
        complex: false,
        variables,
    })?;
    let mut writer = RowWriter::default();
    let mut adjoint = vec![Complex64::ZERO; circuit.topology.unknowns.len()];
    let mut totals = Totals::default();
    let mut row = Vec::new();
    for (index, &frequency) in frequencies.iter().enumerate() {
        run.cancel.check()?;
        adjoint.fill(Complex64::ZERO);
        adjoint[output[0].index()] += 1.0;
        adjoint[output[1].index()] -= 1.0;
        linearised.factor(frequency)?.solve_transpose(&mut adjoint[1..]);
        // The transfer from ground, which has no equation, is zero.
        adjoint[0] = Complex64::ZERO;

        let parts = output_densities(generators.at(&linearised, frequency), &adjoint, frequency)?;
        let density: f64 = parts.iter().sum();
        let gain: Complex64 = input.iter().map(|&(row, value)| adjoint[row] * value).sum();
        let gain = gain.norm_sqr().max(SMALLEST_GAIN);
        if index % interval == 0 {
            row.clear();
            row.extend([frequency, density.sqrt(), (density / gain).sqrt()]);
            row.extend(shares.roots(&parts));
            run.sink.row(&row)?;
        }
        totals.advance(Densities { frequency, gain, parts });
        writer.progress(run, (index + 1) as f64 / frequencies.len() as f64);
    }
    run.sink.end()?;
    if frequencies.len() < 2 {
        return Ok(());
    }
    let input =
        if output::has_branch(circuit, source) { Quantity::Voltage } else { Quantity::Current };
    write_totals(circuit, &totals, &shares, input, run)
}

/// Writes the noise over the whole sweep. `input` is what the noise at the input is.
fn write_totals(
    circuit: &Circuit,
    totals: &Totals,
    shares: &Shares,
    input: Quantity,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let mut variables = vec![
        output::scale("onoise_total", Quantity::Voltage),
        output::scale("inoise_total", input),
    ];
    variables.extend(shares.variables("onoise_total", Quantity::Voltage));
    variables.extend(shares.variables("inoise_total", input));
    run.sink.begin(&TableInfo {
        analysis: INTEGRATED_NOISE,
        title: circuit.title.clone(),
        complex: false,
        variables,
    })?;
    let root = |parts: &[f64]| parts.iter().sum::<f64>().sqrt();
    let mut row = vec![root(&totals.output), root(&totals.input)];
    row.extend(shares.roots(&totals.output));
    row.extend(shares.roots(&totals.input));
    run.sink.row(&row)?;
    run.sink.end()
}

/// The noise generators of a circuit at its operating point.
pub(crate) struct Generators {
    list: Vec<NoiseSource>,
    /// How many of them are the same at every frequency.
    fixed: usize,
}

impl Generators {
    pub(crate) fn new(linearised: &Linearised<'_>) -> Self {
        let cx = linearised.conditions.at(&linearised.solution, false);
        let mut list = Vec::new();
        linearised.circuit.batches.iter().for_each(|batch| batch.noise(&cx, &mut list));
        Self { fixed: list.len(), list }
    }

    /// All generators as they are at one frequency.
    pub(crate) fn at(&mut self, linearised: &Linearised<'_>, frequency: f64) -> &[NoiseSource] {
        let cx = linearised.conditions.at(&linearised.solution, false);
        self.list.truncate(self.fixed);
        for batch in &linearised.circuit.batches {
            batch.noise_at(&cx, frequency, &mut self.list);
        }
        &self.list
    }
}

/// The frequencies of `.noise`.
pub(crate) fn frequencies(sweep: &FrequencySweep) -> SimResult<Vec<f64>> {
    frequency::points(sweep, false)
}

/// What the generators contribute at one frequency.
struct Densities {
    frequency: f64,
    /// Squared gain from the input to the output.
    gain: f64,
    /// Power densities at the output, white and flicker of each generator.
    parts: Vec<f64>,
}

/// Noise power collected over a sweep, for each of [`Densities::parts`].
#[derive(Default)]
struct Totals {
    last: Option<Densities>,
    output: Vec<f64>,
    input: Vec<f64>,
}

impl Totals {
    /// Adds the power between the last frequency and this one. Each part is
    /// integrated by itself, since a sum of power laws is not one.
    fn advance(&mut self, now: Densities) {
        self.output.resize(now.parts.len(), 0.0);
        self.input.resize(now.parts.len(), 0.0);
        if let Some(last) = &self.last {
            for (at, (before, after)) in last.parts.iter().zip(&now.parts).enumerate() {
                let area = |before: f64, after: f64| {
                    power_law_area([last.frequency, before], [now.frequency, after])
                };
                self.output[at] += area(*before, *after);
                self.input[at] += area(before / last.gain, after / now.gain);
            }
        }
        self.last = Some(now);
    }
}

/// The area under the power law `y = a x^b` through two points, which is a
/// straight line on logarithmic axes. Where there is none it is a straight line.
#[must_use]
pub fn power_law_area([x0, y0]: [f64; 2], [x1, y1]: [f64; 2]) -> f64 {
    if x0 <= 0.0 || y0 <= 0.0 || y1 <= 0.0 {
        return (x1 - x0) * (y0 + y1) / 2.0;
    }
    // With t = ln(x / x0) the integrand is x0 y0 exp(u t / t1).
    let exponent = ((x1 / x0) * (y1 / y0)).ln();
    let mean = if exponent == 0.0 { 1.0 } else { exponent.exp_m1() / exponent };
    x0 * y0 * (x1 / x0).ln() * mean
}

fn check_output(circuit: &Circuit, output: [Unknown; 2]) -> SimResult<()> {
    if output.iter().any(|node| node.index() >= circuit.topology.unknowns.len()) {
        return Err(SimError::Request("the noise output is not in the circuit".to_owned()));
    }
    if output[0] == output[1] {
        return Err(SimError::Request(
            "the noise output is measured between a node and itself".to_owned(),
        ));
    }
    Ok(())
}

/// The power densities at the output in V²/Hz: white and flicker noise of each
/// generator.
fn output_densities(
    generators: &[NoiseSource],
    adjoint: &[Complex64],
    frequency: f64,
) -> SimResult<Vec<f64>> {
    let mut parts = Vec::with_capacity(2 * generators.len());
    for generator in generators {
        let flicker = if generator.flicker == 0.0 {
            0.0
        } else {
            generator.flicker / frequency.powf(generator.exponent)
        };
        let transfer = adjoint[generator.to.index()] - adjoint[generator.from.index()];
        let power = transfer.norm_sqr();
        let white = match induced_transfer(generator, adjoint, frequency) {
            Some(induced) => (transfer * generator.white.sqrt() + induced).norm_sqr(),
            None => power * generator.white,
        };
        for (density, contribution) in [(generator.white, white), (flicker, power * flicker)] {
            if !(contribution.is_finite() && contribution >= 0.0) {
                return Err(SimError::Request(format!(
                    "the noise density of `{}` at {frequency} Hz is {density}",
                    generator.name
                )));
            }
            parts.push(contribution);
        }
    }
    Ok(parts)
}

/// What the induced current of a generator adds to the output, where the white
/// noise itself adds its transfer times the root of its density.
pub(crate) fn induced_transfer(
    generator: &NoiseSource,
    adjoint: &[Complex64],
    frequency: f64,
) -> Option<Complex64> {
    let induced = generator.induced.as_ref()?;
    let turn = TAU * frequency * induced.delay;
    let share = turn / turn.hypot(1.0);
    let [first, second] = induced
        .paths()
        .map(|([from, to], share)| (adjoint[to.index()] - adjoint[from.index()]) * share);
    let transfer = first + second;
    Some(transfer * Complex64::new(0.0, share * induced.white.sqrt()))
}

/// The right-hand side that a unit signal of `source` alone produces.
///
/// Each entry is an unknown and its value. The devices only offer the excitation
/// of all sources together. But a source adds its value to `f` linearly, so the
/// change of `f` with the DC value is the same pattern with the opposite sign.
pub fn input_pattern(circuit: &Circuit, source: &str) -> SimResult<Vec<(usize, f64)>> {
    for batch in &circuit.batches {
        let mut changed = [batch.clone()];
        if !changed[0].set_parameter(source, "dc", 0.0)? {
            continue;
        }
        let conditions = Conditions::new(circuit, false);
        let rest = Solution::zero(&circuit.topology);
        let mut evaluation = Evaluation::new(&circuit.topology);
        let mut at_present = |batches: &[Box<dyn DeviceBatch>]| {
            evaluation.run(batches, &conditions.at(&rest, false));
            evaluation.f.clone()
        };
        let off = at_present(&changed);
        changed[0].set_parameter(source, "dc", 1.0)?;
        let on = at_present(&changed);
        let differences = off.iter().zip(&on).map(|(off, on)| off - on).enumerate().skip(1);
        return Ok(differences.filter(|&(_, value)| value != 0.0).collect());
    }
    Err(SimError::Request(format!(
        "the input `{source}` is not a voltage or current source of this circuit"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_laws_are_integrated_exactly() {
        for (exponent, expected) in
            [(0.0, 9.0), (-1.0, 10f64.ln()), (-2.0, 0.9), (1.0, 49.5), (-1.0 + 1e-9, 10f64.ln())]
        {
            let area = power_law_area([1.0, 1.0], [10.0, 10f64.powf(exponent)]);
            assert!((area / expected - 1.0).abs() < 1e-8, "{exponent}: {area}");
        }
    }

    #[test]
    fn a_missing_power_law_is_a_straight_line() {
        assert_eq!(power_law_area([0.0, 2.0], [4.0, 2.0]), 8.0);
        assert_eq!(power_law_area([1.0, 0.0], [3.0, 2.0]), 2.0);
    }
}
