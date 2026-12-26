//! Quantities of devices, such as `@m1[gm]`, computed from results.

use std::borrow::Cow;

use ohmic_base::CancelToken;
use ohmic_device::{AnalysisSpec, DcSweep, EvalContext};
use ohmic_results::{MemorySink, Run, Table, Warnings};
use ohmic_session::{DeviceSetting, Session};

/// Solves the operating point, for quantities asked for before any results
/// exist or after an analysis that keeps none, such as `ac`.
pub(crate) fn operating_point(
    session: &mut Session,
    cancel: &CancelToken,
    warnings: &mut Warnings,
) -> Result<Table, String> {
    let mut sink = MemorySink::default();
    let mut run = Run { sink: &mut sink, observer: warnings, cancel };
    session.run(&AnalysisSpec::Op, &mut run).map_err(|error| error.to_string())?;
    sink.into_tables().pop().ok_or_else(|| "the operating point gave no results".to_owned())
}

/// The quantity at every row of `table`, whose columns after the sweep are
/// the unknowns of the circuit. `sweeps` made the table, the first column of
/// which belongs to the first of them.
pub(crate) fn quantity(
    session: &Session,
    sweeps: &[DcSweep],
    device: &str,
    quantity: &str,
    table: &Table,
) -> Result<Vec<f64>, String> {
    let circuit = &session.deck().circuit;
    let (swept, columns) = table.columns.split_at(table.info.point_columns());
    if columns.len() + 1 != circuit.topology.unknowns.len() {
        return Err("the results do not belong to this circuit".to_owned());
    }
    // Quantities do not read the state, which only limits steps of the solver.
    let state = vec![0.0; circuit.topology.states];
    // Only digital parts set drives, and those have no quantities.
    let drives = vec![0.0; circuit.topology.drives];
    let transient = table.info.analysis == "tran";
    let mut x = vec![0.0; circuit.topology.unknowns.len()];
    let mut present = Cow::Borrowed(session);
    let missing = || format!("there is no `{quantity}` of a device `{device}`");
    let at_row = |row: usize| {
        for (sweep, values) in sweeps.iter().zip(swept) {
            if row == 0 || values[row] != values[row - 1] {
                apply(&mut present, sweep, values[row])?;
            }
        }
        let circuit = &present.deck().circuit;
        for (value, column) in x[1..].iter_mut().zip(columns) {
            *value = column[row];
        }
        let cx = EvalContext {
            x: &x,
            state: &state,
            accepted: None,
            drives: &drives,
            time: if transient { table.columns[0][row] } else { 0.0 },
            transient,
            first_iteration: false,
            from_initial_conditions: false,
            at_rest: false,
            small_signal: false,
            gmin: circuit.options.gmin,
            source_scale: 1.0,
        };
        let mut batches = circuit.batches.iter();
        batches.find_map(|batch| batch.query(device, quantity, &cx)).ok_or_else(missing)
    };
    (0..table.rows()).map(at_row).collect()
}

/// Gives the circuit the value of a sweep. Changes made before stay.
fn apply(present: &mut Cow<'_, Session>, sweep: &DcSweep, value: f64) -> Result<(), String> {
    // As in the analysis: the value of a source, or of a resistor.
    for parameter in ["dc", "r"] {
        let (instance, parameter) = (sweep.target.clone(), parameter.to_owned());
        if present.to_mut().alter(&DeviceSetting { instance, parameter, value }).is_ok() {
            return Ok(());
        }
    }
    let session = present.at_temperature(value).map_err(|error| error.to_string())?;
    *present = Cow::Owned(session);
    Ok(())
}
