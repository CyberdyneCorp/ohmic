//! Quantities of devices, such as `@m1[gm]`, computed from results.

use ohmic_base::CancelToken;
use ohmic_device::{AnalysisSpec, Circuit, EvalContext};
use ohmic_results::{MemorySink, Run, Silent, Table};
use ohmic_session::Session;

/// Solves the operating point, for quantities asked for before any results
/// exist or after an analysis that keeps none, such as `ac`.
pub(crate) fn operating_point(
    session: &mut Session,
    cancel: &CancelToken,
) -> Result<Table, String> {
    let mut sink = MemorySink::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel };
    session.run(&AnalysisSpec::Op, &mut run).map_err(|error| error.to_string())?;
    sink.tables.pop().ok_or_else(|| "the operating point gave no results".to_owned())
}

/// The quantity at every row of `table`, whose columns after the sweep are
/// the unknowns of `circuit`.
pub(crate) fn quantity(
    circuit: &Circuit,
    device: &str,
    quantity: &str,
    table: &Table,
) -> Result<Vec<f64>, String> {
    let columns = &table.columns[table.info.point_columns()..];
    if columns.len() + 1 != circuit.topology.unknowns.len() {
        return Err("the results do not belong to this circuit".to_owned());
    }
    // Quantities do not read the state, which only limits steps of the solver.
    let state = vec![0.0; circuit.topology.states];
    // Only digital parts set drives, and those have no quantities.
    let drives = vec![0.0; circuit.topology.drives];
    let transient = table.info.analysis == "tran";
    let mut x = vec![0.0; circuit.topology.unknowns.len()];
    let at_row = |row: usize| {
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
            small_signal: false,
            gmin: circuit.options.gmin,
            source_scale: 1.0,
        };
        circuit.batches.iter().find_map(|batch| batch.query(device, quantity, &cx))
    };
    let values: Option<Vec<f64>> = (0..table.rows()).map(at_row).collect();
    values.ok_or_else(|| format!("there is no `{quantity}` of a device `{device}`"))
}
