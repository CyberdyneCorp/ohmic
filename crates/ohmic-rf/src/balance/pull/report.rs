//! The tables of `.loadpull`.

use num_complex::Complex64;
use ohmic_base::SimResult;
use ohmic_device::{Circuit, PullRequest};
use ohmic_results::{LOAD_PULL, Quantity, Run, TableInfo, Variable};

use super::chart::is_same;
use super::{Goal, Pulled, Reading};

/// A column with its value for one point.
type Cell = (String, Quantity, f64);

fn begin(
    circuit: &Circuit,
    analysis: &'static str,
    cells: Vec<Cell>,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let variables = cells.into_iter().map(|(name, quantity, _)| Variable { name, quantity });
    let title = circuit.title.clone();
    run.sink.begin(&TableInfo { analysis, title, complex: false, variables: variables.collect() })
}

fn decibels(ratio: f64) -> f64 {
    10.0 * ratio.log10()
}

/// The place in the chart, and the impedance that belongs to it.
fn place(prefix: &str, reflection: Complex64, reference: f64) -> Vec<Cell> {
    let impedance = if is_same(reflection, Complex64::ONE) {
        Complex64::new(f64::INFINITY, 0.0)
    } else {
        reference * (1.0 + reflection) / (1.0 - reflection)
    };
    [
        ("mag", reflection.norm()),
        ("deg", reflection.arg().to_degrees()),
        ("re", reflection.re),
        ("im", reflection.im),
        // Rounding may leave less than nothing at the rim.
        ("r", impedance.re.max(0.0)),
        ("x", impedance.im),
    ]
    .map(|(name, value)| (format!("{prefix}{name}"), Quantity::Other, value))
    .into()
}

/// The row of one point.
fn cells(number: usize, reading: &Reading, request: &PullRequest, found: &Pulled) -> Vec<Cell> {
    let figures = &reading.figures;
    let mut cells = vec![("point".to_owned(), Quantity::Other, number as f64)];
    cells.extend(place("", reading.reflection, found.impedance));
    let mut add = |name: &str, value: f64| cells.push((name.to_owned(), Quantity::Other, value));
    // An open end takes no power, but rounding may leave some of either sign.
    let output = figures.output.max(0.0);
    add("pout", output);
    add("pout_dbm", decibels(1e3 * output));
    let ratio = |goal: Goal| figures.value(goal).unwrap_or(f64::NAN);
    if let (Some(input), Some(available)) = (figures.input, found.available) {
        add("pin", input);
        add("gain", decibels(output / available));
        add("power_gain", decibels(ratio(Goal::PowerGain)));
    }
    if let Some(supply) = figures.supply {
        add("pdc", supply);
        add("efficiency", 100.0 * ratio(Goal::Efficiency));
        if figures.input.is_some() {
            add("pae", 100.0 * ratio(Goal::AddedEfficiency));
        }
    }
    for (name, current) in request.supplies.iter().zip(&figures.currents) {
        cells.push((format!("idc_{name}"), Quantity::Current, *current));
    }
    cells.push(("error".to_owned(), Quantity::Other, reading.error));
    cells
}

/// Writes every point that was solved, in the order of the grid.
pub(super) fn points(
    circuit: &Circuit,
    request: &PullRequest,
    found: &Pulled,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let Some((number, first)) = found.points.first() else { return Ok(()) };
    begin(circuit, LOAD_PULL[0], cells(*number, first, request, found), run)?;
    for (number, reading) in &found.points {
        run.cancel.check()?;
        let cells = cells(*number, reading, request, found);
        run.sink.row(&cells.iter().map(|cell| cell.2).collect::<Vec<_>>())?;
    }
    run.sink.end()
}

/// Writes a single point: how many points there are, and for each quantity its
/// best value with the reflection coefficient and the impedance.
pub(super) fn optima(
    circuit: &Circuit,
    request: &PullRequest,
    found: &Pulled,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let other = |name: &str, value: f64| (name.to_owned(), Quantity::Other, value);
    let mut cells = vec![
        ("frequency".to_owned(), Quantity::Frequency, request.frequency),
        other("points", found.size as f64),
        other("failed", found.failed.len() as f64),
        other("z0", found.impedance),
    ];
    cells.extend(found.available.map(|power| other("pavs", power)));
    for optimum in &found.optima {
        let best = optimum.reading.figures.value(optimum.goal).unwrap_or(f64::NAN);
        let (name, value) = match optimum.goal {
            Goal::Output => ("pout", best),
            Goal::PowerGain => ("power_gain", decibels(best)),
            Goal::Efficiency => ("efficiency", 100.0 * best),
            Goal::AddedEfficiency => ("pae", 100.0 * best),
        };
        cells.push(other(&format!("{name}_max"), value));
        cells.extend(place(&format!("{name}_"), optimum.reading.reflection, found.impedance));
        cells.push(other(&format!("{name}_edge"), f64::from(u8::from(optimum.is_at_edge))));
    }
    let row: Vec<f64> = cells.iter().map(|cell| cell.2).collect();
    begin(circuit, LOAD_PULL[1], cells, run)?;
    run.sink.row(&row)?;
    run.sink.end()
}
