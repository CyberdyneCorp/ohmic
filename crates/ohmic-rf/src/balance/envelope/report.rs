//! The tables of `.env`.

use num_complex::Complex64;
use ohmic_base::{PeriodicFailure, SimResult};
use ohmic_device::{Circuit, EnvelopeRequest, Modulation, Reference};
use ohmic_engine::toolkit::unknown_table;
use ohmic_results::{ENVELOPE, Quantity, Run, TableInfo, Variable, outer_sweep_name};

use super::Envelopes;
use super::figures::{self, Ideal, Samples};

/// The power in watts that decibels count from.
const MILLIWATT: f64 = 1e-3;

/// Writes the envelopes of the chosen product, those of all, the spectrum around the chosen one, and
/// single values.
pub(super) fn write(
    circuit: &Circuit,
    request: &EnvelopeRequest,
    found: &Envelopes,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let product = found.place(request.product).ok_or(PeriodicFailure::NoSource)?;
    let shown = circuit.topology.shown().len();
    let row = |time: usize, product: usize| {
        let values = found.at(time, product).take(shown).skip(1);
        values.flat_map(|value| [value.re, value.im])
    };
    let time = || Variable { name: "time".to_owned(), quantity: Quantity::Time };
    run.sink.begin(&unknown_table(circuit, ENVELOPE[0], true, [time()]))?;
    for (at, time) in found.times.iter().enumerate() {
        run.cancel.check()?;
        run.sink.row(&[*time, 0.0].into_iter().chain(row(at, product)).collect::<Vec<_>>())?;
    }
    run.sink.end()?;

    let outer = Variable { name: outer_sweep_name("frequency"), quantity: Quantity::Frequency };
    run.sink.begin(&unknown_table(circuit, ENVELOPE[1], true, [time(), outer]))?;
    for (product, frequency) in found.frequencies.iter().enumerate() {
        run.cancel.check()?;
        for (at, time) in found.times.iter().enumerate() {
            let leading = [*time, 0.0, *frequency, 0.0].into_iter();
            run.sink.row(&leading.chain(row(at, product)).collect::<Vec<_>>())?;
        }
    }
    run.sink.end()?;
    spectrum(circuit, request, (found, product), run)?;
    summary(circuit, request, (found, product), run)
}

/// The samples from the start of the spectrum on. The last one would be the first of the next period.
fn examined(request: &EnvelopeRequest, found: &Envelopes) -> std::ops::Range<usize> {
    let last = found.times.len() - 1;
    let first = (request.from / request.step - 1e-6).ceil() as usize;
    first.min(last.saturating_sub(1))..last
}

fn spectrum(
    circuit: &Circuit,
    request: &EnvelopeRequest,
    (found, product): (&Envelopes, usize),
    run: &mut Run<'_>,
) -> SimResult<()> {
    let range = examined(request, found);
    let start = found.times[range.start];
    let signals: Vec<Vec<Complex64>> = (1..circuit.topology.shown().len())
        .map(|unknown| found.voltage(product, [unknown, 0])[range.clone()].to_vec())
        .collect();
    let lines = figures::spectra(&signals, request.window, (request.step, start));
    let frequency = Variable { name: "frequency".to_owned(), quantity: Quantity::Frequency };
    run.sink.begin(&unknown_table(circuit, ENVELOPE[2], true, [frequency]))?;
    for (at, offset) in figures::offsets(range.len(), request.step).into_iter().enumerate() {
        run.cancel.check()?;
        let mut row = vec![found.frequencies[product] + offset, 0.0];
        row.extend(lines.iter().flat_map(|line| [line[at].re, line[at].im]));
        run.sink.row(&row)?;
    }
    run.sink.end()
}

/// Whether the product has the carrier of the signal with a minus. A mixer whose oscillator is above
/// the signal turns its spectrum round, which a receiver undoes.
fn is_mirrored(request: &EnvelopeRequest, signal: &Modulation) -> bool {
    let distance = |frequency: f64| (frequency - signal.frequency).abs();
    let carriers = request.steady.tones.iter().zip(request.product);
    let own = carriers.min_by(|a, b| distance(a.0.frequency).total_cmp(&distance(b.0.frequency)));
    own.is_some_and(|(_, factor)| factor < 0)
}

fn summary(
    circuit: &Circuit,
    request: &EnvelopeRequest,
    (found, product): (&Envelopes, usize),
    run: &mut Run<'_>,
) -> SimResult<()> {
    let mut values = vec![("frequency", Quantity::Frequency, found.frequencies[product])];
    let mut add = |name, value| values.push((name, Quantity::Other, value));
    let decibels = |ratio: f64| 10.0 * ratio.log10();
    if let Some(output) = &request.output {
        let envelope = found.voltage(product, output.nodes.map(|node| node.index()));
        let all = Samples { values: &envelope, step: request.step, start: 0.0 };
        let range = examined(request, found);
        let part =
            Samples { values: &envelope[range.clone()], start: found.times[range.start], ..all };
        // The constant part has no peak value.
        let factor = if request.product == [0, 0] { 1.0 } else { 0.5 } / output.load;
        let power = figures::channels(part, request.window, factor, output.channel);
        add("pout", power.power);
        add("pout_dbm", decibels(power.power / MILLIWATT));
        add("papr", decibels(power.peak));
        if let Some([lower, upper]) = power.neighbours {
            add("acpr_lower", decibels(lower));
            add("acpr_upper", decibels(upper));
        }
        let voltage;
        let mut compared = envelope[range.start..].to_vec();
        let ideal = match &output.reference {
            None => None,
            Some(Reference::Source(modulation)) => {
                if is_mirrored(request, modulation) {
                    compared.iter_mut().for_each(|value| *value = value.conj());
                }
                Some(Ideal::Source(modulation))
            }
            Some(Reference::Voltage { nodes, symbol }) => {
                voltage = found.voltage(product, nodes.map(|node| node.index()));
                Some(Ideal::Samples(Samples { values: &voltage[range.start..], ..part }, *symbol))
            }
        };
        if let Some(ideal) = ideal {
            let quality = figures::quality(Samples { values: &compared, ..part }, &ideal);
            let of = |value: fn(&figures::Quality) -> f64| quality.as_ref().map_or(f64::NAN, value);
            add("evm", of(|found| 100.0 * found.error));
            add("evm_peak", of(|found| 100.0 * found.peak));
            add("gain", of(|found| found.gain.norm()));
            add("phase", of(|found| found.gain.arg().to_degrees()));
            add("delay", of(|found| found.delay));
            add("symbols", quality.map_or(0.0, |found| found.symbols as f64));
        }
    }
    let accuracy = found.accuracy.as_ref();
    add("truncation", accuracy.map_or(f64::NAN, |found| found.truncation.value));
    add("aliasing", accuracy.map_or(f64::NAN, |found| found.aliasing.value));
    add("steps", found.steps as f64);
    let variables = values.iter();
    run.sink.begin(&TableInfo {
        analysis: ENVELOPE[3],
        title: circuit.title.clone(),
        complex: false,
        variables: variables
            .map(|&(name, quantity, _)| Variable { name: name.to_owned(), quantity })
            .collect(),
    })?;
    run.sink.row(&values.iter().map(|value| value.2).collect::<Vec<_>>())?;
    run.sink.end()
}
