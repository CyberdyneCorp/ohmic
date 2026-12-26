//! The tables that both methods write.

use ohmic_base::SimResult;
use ohmic_device::Circuit;
use ohmic_engine::toolkit::unknown_table;
use ohmic_results::{Quantity, Run, TableInfo, Variable};

use crate::orbit::Orbit;
use crate::shooting::Steady;
use crate::spectrum::Spectrum;

/// Most multipliers in a table.
const MOST_MULTIPLIERS: usize = 10;
/// Stands for a stability that the errors do not let decide.
const UNDECIDED: f64 = 0.5;
/// Disturbances that shrink below this share in one period are left out.
const LEAST_MULTIPLIER: f64 = 1e-6;

fn scale(name: &str, quantity: Quantity) -> Option<Variable> {
    Some(Variable { name: name.to_owned(), quantity })
}

/// Writes one period, with its end, so that the waveform closes.
pub(crate) fn waveforms(
    circuit: &Circuit,
    name: &'static str,
    orbit: &Orbit,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let time = scale("time", Quantity::Time);
    run.sink.begin(&unknown_table(circuit, name, false, time))?;
    let rows = orbit.times.iter().copied().zip(&orbit.points);
    let end = orbit.points.first().map(|first| (orbit.times[0] + orbit.period(), first));
    let mut row = Vec::new();
    for (time, point) in rows.chain(end) {
        run.cancel.check()?;
        row.clear();
        row.push(time);
        row.extend_from_slice(&point.x[1..]);
        run.sink.row(&row)?;
    }
    run.sink.end()
}

/// Writes the amplitude of every product.
pub(crate) fn spectrum(
    circuit: &Circuit,
    name: &'static str,
    spectrum: &Spectrum,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let frequency = scale("frequency", Quantity::Frequency);
    run.sink.begin(&unknown_table(circuit, name, true, frequency))?;
    let mut row = Vec::new();
    for (frequency, amplitudes) in spectrum.frequencies.iter().zip(&spectrum.amplitudes) {
        run.cancel.check()?;
        row.clear();
        row.extend([*frequency, 0.0]);
        row.extend(amplitudes[1..].iter().flat_map(|value| [value.re, value.im]));
        run.sink.row(&row)?;
    }
    run.sink.end()
}

/// Writes a single point about the quality of a steady state: the frequency,
/// the error of the time steps, 1 if the state is stable, 0 if not, and the
/// largest multipliers. An oscillator has one more, that of its phase.
pub(crate) fn quality(circuit: &Circuit, steady: &Steady, run: &mut Run<'_>) -> SimResult<()> {
    let stable = match steady.is_stable() {
        Some(true) => 1.0,
        Some(false) => 0.0,
        None => UNDECIDED,
    };
    let mut row = vec![steady.orbit.frequency, 0.0, steady.error, 0.0, stable, 0.0];
    let mut variables: Vec<Variable> = [
        scale("frequency", Quantity::Frequency),
        scale("error", Quantity::Other),
        scale("stable", Quantity::Other),
    ]
    .into_iter()
    .flatten()
    .collect();
    if let Some(phase) = steady.phase {
        variables.extend(scale("phase", Quantity::Other));
        row.extend([phase, 0.0]);
    }
    let lasting = steady.multipliers.iter().filter(|value| value.norm() > LEAST_MULTIPLIER);
    for (index, value) in lasting.take(MOST_MULTIPLIERS).enumerate() {
        let name = format!("multiplier{}", index + 1);
        variables.push(Variable { name, quantity: Quantity::Other });
        row.extend([value.re, value.im]);
    }
    let title = unknown_table(circuit, "pssinfo", true, None).title;
    run.sink.begin(&TableInfo { analysis: "pssinfo", title, complex: true, variables })?;
    run.sink.row(&row)?;
    run.sink.end()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

    use num_complex::Complex64;
    use ohmic_base::{CancelToken, SimError};
    use ohmic_engine::toolkit::Point;
    use ohmic_results::{MemorySink, Silent, Table};

    use super::*;

    fn circuit() -> Circuit {
        let netlist = "test\nV1 a 0 1\nR1 a 0 1\n.end\n".to_owned();
        ohmic_circuit::load("test.cir".into(), netlist, &[]).deck.unwrap().circuit
    }

    fn written(
        cancel: &CancelToken,
        write: impl FnOnce(&mut Run<'_>) -> SimResult<()>,
    ) -> SimResult<Table> {
        let mut sink = MemorySink::default();
        write(&mut Run { sink: &mut sink, observer: &mut Silent, cancel })?;
        Ok(sink.into_tables().remove(0))
    }

    fn orbit() -> Orbit {
        let point = |v: f64| Point { x: vec![0.0, v, -v], state: vec![] };
        Orbit::new(2.0, false, vec![1.0, 1.25], vec![point(3.0), point(5.0)]).unwrap()
    }

    #[test]
    fn a_waveform_closes() {
        let cancel = CancelToken::default();
        let table = written(&cancel, |run| waveforms(&circuit(), "pss", &orbit(), run)).unwrap();
        let names: Vec<&str> = table.info.variables.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(names, ["time", "v(a)", "i(v1)"]);
        assert_eq!((table.info.analysis, table.info.complex, table.complete), ("pss", false, true));
        assert_eq!(
            table.columns,
            [vec![1.0, 1.25, 1.5], vec![3.0, 5.0, 3.0], vec![-3.0, -5.0, -3.0]]
        );
    }

    #[test]
    fn amplitudes_are_pairs() {
        let value = |re, im| Complex64::new(re, im);
        let found = Spectrum {
            products: vec![[0, 0], [1, 0]],
            frequencies: vec![0.0, 2.0],
            amplitudes: vec![
                vec![value(0.0, 0.0), value(4.0, 0.0), value(5.0, 0.0)],
                vec![value(0.0, 0.0), value(1.0, 2.0), value(3.0, -4.0)],
            ],
        };
        let cancel = CancelToken::default();
        let table = written(&cancel, |run| spectrum(&circuit(), "hb", &found, run)).unwrap();
        assert!(table.info.complex);
        assert_eq!(
            table.columns,
            [vec![0.0, 0.0, 2.0, 0.0], vec![4.0, 0.0, 1.0, 2.0], vec![5.0, 0.0, 3.0, -4.0]]
        );
    }

    #[test]
    fn writing_can_be_cancelled() {
        let cancel = CancelToken::default();
        cancel.cancel();
        let result = written(&cancel, |run| waveforms(&circuit(), "pss", &orbit(), run));
        assert!(matches!(result, Err(SimError::Cancelled)));
    }
}
