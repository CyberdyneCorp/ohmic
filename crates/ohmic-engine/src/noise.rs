//! Noise analysis by the adjoint method.
//!
//! One transposed solve gives the transfer from every pair of nodes to the
//! output, so that its cost does not depend on the number of noise sources.

use num_complex::Complex64;
use ohmic_base::{SimError, SimResult, Unknown};
use ohmic_device::{Circuit, DeviceBatch, FrequencySweep, NoiseSource};
use ohmic_results::{Quantity, Run, TableInfo};

use crate::ac::Linearised;
use crate::evaluate::{Conditions, Evaluation, Solution};
use crate::frequency;
use crate::output::{self, RowWriter};

/// Smallest squared gain used to refer noise to the input, as in ngspice. It
/// keeps the result finite where the input does not reach the output.
const SMALLEST_GAIN: f64 = 1e-20;

/// Runs `.noise`.
pub(crate) fn run(
    circuit: &Circuit,
    output: [Unknown; 2],
    source: &str,
    sweep: &FrequencySweep,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let frequencies = frequency::points(sweep, false)?;
    check_output(circuit, output)?;
    let input = input_pattern(circuit, source)?;
    let mut linearised = Linearised::new(circuit, run.observer, run.cancel)?;
    let mut generators = Vec::new();
    let cx = linearised.conditions.at(&linearised.solution, false);
    for batch in &circuit.batches {
        batch.noise(&cx, &mut generators);
    }

    run.sink.begin(&TableInfo {
        analysis: "noise",
        title: circuit.title.clone(),
        complex: false,
        variables: vec![
            output::scale("frequency", Quantity::Frequency),
            output::scale("onoise_spectrum", Quantity::NoiseDensity),
            output::scale("inoise_spectrum", Quantity::NoiseDensity),
        ],
    })?;
    let mut writer = RowWriter::default();
    let mut adjoint = vec![Complex64::ZERO; circuit.topology.unknowns.len()];
    for (index, &frequency) in frequencies.iter().enumerate() {
        run.cancel.check()?;
        adjoint.fill(Complex64::ZERO);
        adjoint[output[0].index()] += 1.0;
        adjoint[output[1].index()] -= 1.0;
        linearised.factor(frequency)?.solve_transpose(&mut adjoint[1..]);
        // The transfer from ground, which has no equation, is zero.
        adjoint[0] = Complex64::ZERO;

        let density = output_density(&generators, &adjoint, frequency)?;
        let gain: Complex64 = input.iter().map(|&(row, value)| adjoint[row] * value).sum();
        let referred = density / gain.norm_sqr().max(SMALLEST_GAIN);
        run.sink.row(&[frequency, density.sqrt(), referred.sqrt()])?;
        writer.progress(run, (index + 1) as f64 / frequencies.len() as f64);
    }
    run.sink.end()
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

/// The power density at the output in V²/Hz.
fn output_density(
    generators: &[NoiseSource],
    adjoint: &[Complex64],
    frequency: f64,
) -> SimResult<f64> {
    let mut sum = 0.0;
    for generator in generators {
        let mut density = generator.white;
        if generator.flicker != 0.0 {
            density += generator.flicker / frequency.powf(generator.exponent);
        }
        let transfer = adjoint[generator.to.index()] - adjoint[generator.from.index()];
        let contribution = transfer.norm_sqr() * density;
        if !(contribution.is_finite() && contribution >= 0.0) {
            return Err(SimError::Request(format!(
                "the noise density of `{}` at {frequency} Hz is {density}",
                generator.name
            )));
        }
        sum += contribution;
    }
    Ok(sum)
}

/// The right-hand side that a unit signal of `source` alone produces.
///
/// The devices only offer the excitation of all sources together. But a
/// source adds its value to `f` linearly, so the change of `f` with the DC
/// value is the same pattern with the opposite sign.
pub(crate) fn input_pattern(circuit: &Circuit, source: &str) -> SimResult<Vec<(usize, f64)>> {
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
