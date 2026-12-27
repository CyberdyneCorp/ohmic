//! The tables of `.pnoise`.

use ohmic_base::SimResult;
use ohmic_device::{Circuit, UnknownKind};
use ohmic_results::{PERIODIC_NOISE, Quantity, Run, TableInfo, Variable};

use super::PeriodicNoise;

fn begin(
    circuit: &Circuit,
    analysis: &'static str,
    variables: Vec<(String, Quantity)>,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let variables = variables.into_iter().map(|(name, quantity)| Variable { name, quantity });
    let title = circuit.title.clone();
    run.sink.begin(&TableInfo { analysis, title, complex: false, variables: variables.collect() })
}

/// Writes the densities by the offset from the harmonic: their sum, that sum
/// referred to the input, the phase noise in dBc/Hz, and the part of each element.
pub(crate) fn densities(
    circuit: &Circuit,
    found: &PeriodicNoise,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let mut columns = vec![
        ("frequency".to_owned(), Quantity::Frequency, found.frequencies.clone()),
        ("onoise_spectrum".to_owned(), Quantity::NoiseDensity, roots(&found.output)),
    ];
    if let Some(gain) = &found.gain {
        let input: Vec<f64> = found.output.iter().zip(gain).map(|(s, g)| (s / g).sqrt()).collect();
        columns.push(("inoise_spectrum".to_owned(), Quantity::NoiseDensity, input));
    }
    if let Some(phase) = &found.phase {
        let decibels = phase.relative.iter().map(|value| 10.0 * value.log10()).collect();
        columns.push(("phase_noise".to_owned(), Quantity::Other, decibels));
    }
    for (element, parts) in &found.elements {
        columns.push((format!("onoise_{element}"), Quantity::NoiseDensity, roots(parts)));
    }
    let names = columns.iter().map(|(name, quantity, _)| (name.clone(), *quantity)).collect();
    begin(circuit, PERIODIC_NOISE[0], names, run)?;
    let mut row = Vec::with_capacity(columns.len());
    for at in 0..found.frequencies.len() {
        run.cancel.check()?;
        row.clear();
        row.extend(columns.iter().map(|(_, _, values)| values[at]));
        run.sink.row(&row)?;
    }
    run.sink.end()
}

/// Densities per root of hertz. Rounding may leave a sum just below zero.
fn roots(densities: &[f64]) -> Vec<f64> {
    densities.iter().map(|density| density.max(0.0).sqrt()).collect()
}

/// Writes a single point: the fundamental, the estimated error, the totals over
/// the frequencies, and for an oscillator what its white noise does to the phase.
pub(crate) fn summary(
    circuit: &Circuit,
    found: &PeriodicNoise,
    source: Option<&str>,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let mut values = vec![
        ("frequency", Quantity::Frequency, found.fundamental),
        ("error", Quantity::Other, found.error),
    ];
    values.extend(found.second.map(|second| ("frequency2", Quantity::Frequency, second)));
    if let Some([output, input]) = found.totals {
        values.push(("onoise_total", Quantity::Voltage, output.max(0.0).sqrt()));
        if let Some(source) = source {
            let mut unknowns = circuit.topology.unknowns.iter();
            let has_branch =
                unknowns.any(|info| info.kind == UnknownKind::Current && info.name == source);
            let quantity = if has_branch { Quantity::Voltage } else { Quantity::Current };
            values.push(("inoise_total", quantity, input.max(0.0).sqrt()));
        }
    }
    if let Some(phase) = &found.phase {
        values.extend([
            ("amplitude", Quantity::Voltage, phase.amplitude),
            ("diffusion", Quantity::Time, phase.diffusion),
            ("linewidth", Quantity::Frequency, phase.linewidth(found.fundamental)),
            ("jitter", Quantity::Time, phase.jitter(found.fundamental)),
            ("limit", Quantity::Frequency, phase.limit),
        ]);
    }
    let names = values.iter().map(|(name, quantity, _)| ((*name).to_owned(), *quantity));
    begin(circuit, PERIODIC_NOISE[1], names.collect(), run)?;
    let row: Vec<f64> = values.iter().map(|(_, _, value)| *value).collect();
    run.sink.row(&row)?;
    run.sink.end()
}
