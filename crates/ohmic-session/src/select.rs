//! Moves finished tables to other sinks and picks the columns to keep.

use ohmic_base::SimResult;
use ohmic_circuit::Save;
use ohmic_results::{FilterSink, MemorySink, Missing, ResultSink, Signal, Table};

/// The outcome of [`select`].
#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    /// The scale and the requested columns, in the order requested.
    pub table: Table,
    /// Requests for this analysis that the table cannot satisfy.
    pub missing: Vec<Save>,
}

/// Sends every row of `table` to `sink`, as the analysis that made it did. With a
/// [`CsvWriter`](ohmic_results::CsvWriter) this writes a file.
///
/// The end is announced for partial tables too, so that files stay readable.
/// Check [`Table::complete`] to tell the user about them.
pub fn replay(table: &Table, sink: &mut dyn ResultSink) -> SimResult<()> {
    sink.begin(&table.info)?;
    let width = table.info.values_per_cell();
    let mut row = Vec::with_capacity(table.info.row_len());
    let openings = table.openings.in_order();
    let mut openings = openings.into_iter().peekable();
    for index in 0..table.rows() {
        if openings.peek().is_some() {
            let now = table.columns[0][index * width];
            while let Some((at, column, is_open)) = openings.next_if(|next| next.0 <= now) {
                sink.opening(at, column, is_open)?;
            }
        }
        row.clear();
        for column in &table.columns {
            row.extend_from_slice(&column[index * width..(index + 1) * width]);
        }
        sink.row(&row)?;
    }
    for (at, column, is_open) in openings {
        sink.opening(at, column, is_open)?;
    }
    sink.end()
}

/// Reduces `table` to the signals in `saves` that ask for its analysis, named
/// as [`Signal::resolve`] accepts them or `all`.
///
/// One save list usually serves several analyses, so names that this table
/// lacks are listed in [`Selection::missing`]. When it has none of the names,
/// every column is kept: a simulation is never lost to a typing error.
pub fn select(table: &Table, saves: &[Save]) -> SimResult<Selection> {
    let known = |signal: &str| {
        signal.eq_ignore_ascii_case("all") || Signal::resolve(&table.info, signal).is_ok()
    };
    let (mut found, mut missing) = (Vec::new(), Vec::new());
    for save in saves.iter().filter(|save| save.applies_to(table.info.requested_as())) {
        if !known(save.signal.trim()) {
            missing.push(save.clone());
        } else if !found.contains(&save.signal) {
            found.push(save.signal.clone());
        }
    }
    let mut memory = MemorySink::default();
    replay(table, &mut FilterSink::new(&mut memory, found, Missing::Fail))?;
    let mut selected = memory.into_tables().pop().unwrap_or_else(|| table.clone());
    selected.complete = table.complete;
    Ok(Selection { table: selected, missing })
}

#[cfg(test)]
mod tests {
    use ohmic_results::{Openings, Quantity, TableInfo, Variable};

    use super::*;

    fn table(complex: bool) -> Table {
        let variable = |name: &str, quantity| Variable { name: name.to_owned(), quantity };
        Table {
            info: TableInfo {
                analysis: if complex { "ac" } else { "tran" },
                title: "t".to_owned(),
                complex,
                variables: vec![
                    variable("time", Quantity::Time),
                    variable("v(a)", Quantity::Voltage),
                    variable("v(b)", Quantity::Voltage),
                ],
            },
            columns: vec![vec![0.0, 1.0], vec![3.0, 4.0], vec![5.0, 6.0]],
            complete: false,
            openings: Openings::default(),
        }
    }

    fn save(analysis: Option<&'static str>, signal: &str) -> Save {
        Save { analysis, signal: signal.to_owned() }
    }

    #[test]
    fn requests_for_another_analysis_do_not_count() {
        let saves = [save(Some("ac"), "v(a)"), save(Some("tran"), "v(b)"), save(None, "v(b)")];
        let names = |complex| {
            let Selection { table, missing } = select(&table(complex), &saves).unwrap();
            assert!(missing.is_empty(), "{missing:?}");
            table.info.variables.into_iter().map(|v| v.name).collect::<Vec<_>>()
        };
        assert_eq!(names(false), ["time", "v(b)"]);
        assert_eq!(names(true), ["time", "v(a)", "v(b)"]);
        assert_eq!(select(&table(false), &saves[..1]).unwrap().table, table(false));
    }

    #[test]
    fn replay_reproduces_real_and_complex_tables() {
        for complex in [false, true] {
            let table = table(complex);
            let mut memory = MemorySink::default();
            replay(&table, &mut memory).unwrap();
            assert_eq!(memory.into_tables(), [Table { complete: true, ..table }]);
        }
    }

    #[test]
    fn requested_columns_follow_the_scale() {
        let saves = ["v(nope)", "v(b,a)", "b"].map(|name| save(None, name));
        let Selection { table, missing } = select(&table(false), &saves).unwrap();
        assert_eq!(table.columns, [[0.0, 1.0], [2.0, 2.0], [5.0, 6.0]]);
        assert_eq!(missing, [save(None, "v(nope)")]);
        assert!(!table.complete, "a partial table stays partial");
    }

    #[test]
    fn everything_is_kept_when_nothing_matches() {
        for saves in [vec![], vec![save(None, "v(nope)")], vec![save(None, "ALL")]] {
            assert_eq!(select(&table(false), &saves).unwrap().table, table(false));
        }
    }
}
