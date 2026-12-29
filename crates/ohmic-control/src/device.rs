//! Quantities of devices, such as `@m1[gm]`, computed from results.

use ohmic_base::CancelToken;
use ohmic_device::{AnalysisSpec, DcSweep};
use ohmic_results::{MemorySink, Notes, Run, Table};
use ohmic_session::{RowReader, Session};

/// Solves the operating point, for quantities asked for before any results
/// exist or after an analysis that keeps none, such as `ac`.
pub(crate) fn operating_point(
    session: &mut Session,
    cancel: &CancelToken,
    notes: &mut Notes,
) -> Result<Table, String> {
    let mut sink = MemorySink::default();
    let mut run = Run { sink: &mut sink, observer: notes, cancel };
    session.run(&AnalysisSpec::Op, &mut run).map_err(|error| error.to_string())?;
    sink.into_tables().pop().ok_or_else(|| "the operating point gave no results".to_owned())
}

/// The quantities of each device at the last row of `table`, as [`quantity`] gives them.
pub(crate) fn last_quantities(
    session: &Session,
    sweeps: &[DcSweep],
    wanted: &[(String, Vec<String>)],
    table: &Table,
) -> Result<Vec<Vec<Option<f64>>>, String> {
    let row = table.rows().checked_sub(1).ok_or("the results have no points")?;
    let (points, unknowns) = table.columns.split_at(table.info.point_columns());
    let point: Vec<f64> = points.iter().map(|column| column[row]).collect();
    let mut reader = RowReader::new(session, sweeps);
    reader
        .go_to(&point, unknowns.iter().map(|column| column[row]), table.info.analysis == "tran")
        .map_err(|error| error.to_string())?;
    let of = |(device, names): &(String, Vec<String>)| {
        names.iter().map(|name| reader.quantity(device, name)).collect()
    };
    Ok(wanted.iter().map(of).collect())
}

/// The quantity at every row of `table`, whose columns after the sweep start
/// with the unknowns of the circuit. `sweeps` made the table, the first column
/// of which belongs to the first of them.
pub(crate) fn quantity(
    session: &Session,
    sweeps: &[DcSweep],
    device: &str,
    quantity: &str,
    table: &Table,
) -> Result<Vec<f64>, String> {
    let (points, unknowns) = table.columns.split_at(table.info.point_columns());
    let is_transient = table.info.analysis == "tran";
    let mut reader = RowReader::new(session, sweeps);
    let missing = || format!("there is no `{quantity}` of a device `{device}`");
    let at_row = |row: usize| {
        let point: Vec<f64> = points.iter().map(|column| column[row]).collect();
        reader
            .go_to(&point, unknowns.iter().map(|column| column[row]), is_transient)
            .map_err(|error| error.to_string())?;
        reader.quantity(device, quantity).ok_or_else(missing)
    };
    (0..table.rows()).map(at_row).collect()
}
