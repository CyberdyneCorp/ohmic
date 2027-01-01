//! Moves finished tables to other sinks and picks the columns to keep.

use std::collections::HashSet;

use ohmic_base::SimResult;
use ohmic_circuit::Save;
use ohmic_results::{
    FilterSink, MemorySink, Missing, ResultSink, Signal, Table, TableInfo, kept_signals,
};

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
    let (found, missing) = requested(&table.info, saves);
    Ok(Selection { table: copy(table, found)?, missing })
}

/// Like [`select`], for a table that is not needed any more. A long one then does not need twice
/// the memory, unless the requests ask for more than columns, such as a difference.
pub fn select_from(mut table: Table, saves: &[Save]) -> SimResult<Selection> {
    let (found, missing) = requested(&table.info, saves);
    let signals = kept_signals(&table.info, found.clone())?;
    let columns: Vec<usize> = signals.iter().filter_map(Signal::as_column).collect();
    let different: HashSet<usize> = columns.iter().copied().collect();
    let can_move = table.openings.is_empty()
        && columns.len() == signals.len()
        && different.len() == signals.len();
    if !can_move {
        return Ok(Selection { table: copy(&table, found)?, missing });
    }
    table.columns =
        columns.iter().map(|column| std::mem::take(&mut table.columns[*column])).collect();
    table.info.variables = signals.into_iter().map(|signal| signal.variable).collect();
    Ok(Selection { table, missing })
}

/// Does while an analysis runs what [`select`] does with its tables afterwards, so that they need
/// not be in memory.
pub struct SelectSink<S: ResultSink> {
    filter: FilterSink<S>,
    saves: Vec<Save>,
    missing: Vec<Vec<Save>>,
}

impl<S: ResultSink> SelectSink<S> {
    /// Passes the signals in `saves` on to `inner`.
    pub fn new(inner: S, saves: Vec<Save>) -> Self {
        let filter = FilterSink::new(inner, Vec::new(), Missing::Fail);
        Self { filter, saves, missing: Vec::new() }
    }

    /// The sink behind this one, and for each table the requests that it cannot satisfy.
    pub fn into_parts(self) -> (S, Vec<Vec<Save>>) {
        (self.filter.into_inner(), self.missing)
    }
}

impl<S: ResultSink> ResultSink for SelectSink<S> {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        let (found, missing) = requested(info, &self.saves);
        self.missing.push(missing);
        self.filter.choose(found);
        self.filter.begin(info)
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        self.filter.row(row)
    }

    fn terminal_currents(&mut self, at: f64, currents: &[f64]) -> SimResult<()> {
        self.filter.terminal_currents(at, currents)
    }

    fn opening(&mut self, at: f64, column: usize, is_open: bool) -> SimResult<()> {
        self.filter.opening(at, column, is_open)
    }

    fn end(&mut self) -> SimResult<()> {
        self.filter.end()
    }
}

/// The names in `saves` that a table has, each once, and the requests for it that it lacks.
fn requested(info: &TableInfo, saves: &[Save]) -> (Vec<String>, Vec<Save>) {
    let known =
        |signal: &str| signal.eq_ignore_ascii_case("all") || Signal::resolve(info, signal).is_ok();
    let (mut found, mut missing) = (Vec::new(), Vec::new());
    for save in saves.iter().filter(|save| save.applies_to(info.requested_as())) {
        if !known(save.signal.trim()) {
            missing.push(save.clone());
        } else if !found.contains(&save.signal) {
            found.push(save.signal.clone());
        }
    }
    (found, missing)
}

fn copy(table: &Table, signals: Vec<String>) -> SimResult<Table> {
    let mut memory = MemorySink::default();
    replay(table, &mut FilterSink::new(&mut memory, signals, Missing::Fail))?;
    let mut selected = memory.into_tables().pop().unwrap_or_else(|| table.clone());
    selected.complete = table.complete;
    Ok(selected)
}

#[cfg(test)]
mod tests {
    use ohmic_results::{Openings, Quantity, Variable};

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
    fn columns_move_out_of_a_table_that_is_given_away() {
        let whole = table(false);
        let place = whole.columns[2].as_ptr();
        let saves = [save(None, "v(b)"), save(None, "v(nope)")];
        let expected = select(&whole, &saves).unwrap();
        let selection = select_from(whole, &saves).unwrap();
        assert_eq!(selection, expected);
        assert_eq!(selection.table.columns[1].as_ptr(), place, "the column was copied");
    }

    #[test]
    fn a_table_that_is_given_away_gives_the_same_selection() {
        let lists: [&[&str]; 6] =
            [&[], &["all"], &["b", "time", "a"], &["v(a,b)", "a"], &["v(a,0)", "a"], &["nope"]];
        let mut opened = table(false);
        opened.openings.set(2, 0.5, true);
        for table in [table(false), table(true), opened] {
            for names in lists {
                let saves: Vec<Save> = names.iter().map(|name| save(None, name)).collect();
                let expected = select(&table, &saves).unwrap();
                assert_eq!(select_from(table.clone(), &saves).unwrap(), expected, "{names:?}");
            }
        }
    }

    #[test]
    fn selecting_while_rows_arrive_gives_the_same() {
        let lists: [&[&str]; 5] = [&[], &["all"], &["b", "nope", "a"], &["v(a,b)"], &["nope"]];
        for names in lists {
            let saves: Vec<Save> = names.iter().map(|name| save(None, name)).collect();
            let mut sink = SelectSink::new(MemorySink::default(), saves.clone());
            let tables = [table(false), table(true)];
            tables.iter().for_each(|table| replay(table, &mut sink).unwrap());
            let (memory, missing) = sink.into_parts();
            for ((table, given), missing) in tables.iter().zip(memory.into_tables()).zip(missing) {
                let given = Table { complete: false, ..given };
                assert_eq!(select(table, &saves).unwrap(), Selection { table: given, missing });
            }
        }
    }

    #[test]
    fn everything_is_kept_when_nothing_matches() {
        for saves in [vec![], vec![save(None, "v(nope)")], vec![save(None, "ALL")]] {
            assert_eq!(select(&table(false), &saves).unwrap().table, table(false));
        }
    }
}
