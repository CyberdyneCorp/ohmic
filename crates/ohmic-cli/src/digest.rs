//! What the report says about a table, found while its rows pass by.

use ohmic_base::{CancelToken, SimError, SimResult};
use ohmic_results::{ResultSink, Table, TableInfo};
use ohmic_session::{Save, SelectSink};

/// The smallest and the largest of some numbers, or NaN if there is none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Range {
    pub(crate) least: f64,
    pub(crate) most: f64,
}

impl Range {
    const NONE: Self = Self { least: f64::NAN, most: f64::NAN };

    fn add(&mut self, number: f64) {
        self.least = self.least.min(number);
        self.most = self.most.max(number);
    }
}

/// What is known of a column.
#[derive(Clone, Debug)]
struct Column {
    /// Of the values, or of their real parts.
    values: Range,
    /// Of the magnitudes, in a complex table.
    magnitudes: Range,
    /// Whether every imaginary part is zero.
    is_real: bool,
}

impl Column {
    const NONE: Self = Self { values: Range::NONE, magnitudes: Range::NONE, is_real: true };

    /// Takes the value of one row, with its imaginary part in a complex table.
    fn add(&mut self, cell: &[f64]) {
        match *cell {
            [value] => self.values.add(value),
            [re, im] => {
                self.values.add(re);
                self.magnitudes.add(re.hypot(im));
                self.is_real &= im == 0.0;
            }
            _ => {}
        }
    }
}

/// A table without most of its values.
#[derive(Clone, Debug)]
pub(crate) struct Digest {
    pub(crate) info: TableInfo,
    pub(crate) rows: usize,
    /// Whether the analysis finished.
    pub(crate) complete: bool,
    /// The first and the last row, empty without rows.
    pub(crate) first: Vec<f64>,
    pub(crate) last: Vec<f64>,
    columns: Vec<Column>,
}

impl Digest {
    /// Of a table that has no rows yet.
    fn new(info: &TableInfo) -> Self {
        Self {
            info: info.clone(),
            rows: 0,
            complete: false,
            first: Vec::new(),
            last: Vec::new(),
            columns: vec![Column::NONE; info.variables.len()],
        }
    }

    /// Of a table in memory.
    pub(crate) fn of(table: &Table) -> Self {
        let (width, rows) = (table.info.values_per_cell(), table.rows());
        let row = |at: usize| -> Vec<f64> {
            let cells = table.columns.iter().filter_map(|column| column.get(at * width..));
            cells.flat_map(|rest| rest.iter().take(width).copied()).collect()
        };
        let mut digest = Self { rows, complete: table.complete, ..Self::new(&table.info) };
        if let Some(last) = rows.checked_sub(1) {
            (digest.first, digest.last) = (row(0), row(last));
        }
        for (column, values) in digest.columns.iter_mut().zip(&table.columns) {
            values.chunks_exact(width).for_each(|cell| column.add(cell));
        }
        digest
    }

    fn add(&mut self, row: &[f64]) {
        if self.rows == 0 {
            self.first = row.to_vec();
        }
        self.rows += 1;
        self.last.clear();
        self.last.extend_from_slice(row);
        let cells = row.chunks_exact(self.info.values_per_cell());
        self.columns.iter_mut().zip(cells).for_each(|(column, cell)| column.add(cell));
    }

    /// The range of a column. That of a complex one is of its magnitudes, unless `is_plain` says
    /// that it may be a number with a sign and no imaginary part contradicts that.
    pub(crate) fn range(&self, column: usize, is_plain: bool) -> Range {
        let Column { values, magnitudes, is_real } = &self.columns[column];
        if self.info.complex && !(is_plain && *is_real) { *magnitudes } else { *values }
    }

    /// The last value of a column, by the same rule.
    pub(crate) fn last_value(&self, column: usize, is_plain: bool) -> f64 {
        let width = self.info.values_per_cell();
        match self.last.get(column * width..(column + 1) * width) {
            Some(&[re, im]) if !(is_plain && self.columns[column].is_real) => re.hypot(im),
            Some(&[value, ..]) => value,
            _ => f64::NAN,
        }
    }
}

/// What the report keeps of a table.
pub(crate) struct Shown {
    pub(crate) digest: Digest,
    /// The names in the save list that the table lacks.
    pub(crate) missing: Vec<Save>,
}

/// Writes rows to a file while they are computed, and keeps only a digest of each table.
pub(crate) struct Stream<'a> {
    file: &'a mut dyn ResultSink,
    digests: Vec<Digest>,
    /// Why the file could not be written.
    error: Option<SimError>,
    cancel: &'a CancelToken,
}

impl<'a> Stream<'a> {
    /// The signals in `saves` go to `file`. After an error there, `cancel` stops the simulation.
    pub(crate) fn new(
        file: &'a mut dyn ResultSink,
        saves: &[Save],
        cancel: &'a CancelToken,
    ) -> SelectSink<Self> {
        SelectSink::new(Self { file, digests: Vec::new(), error: None, cancel }, saves.to_vec())
    }

    /// The tables in their order, or why they could not be written.
    pub(crate) fn finish(rows: SelectSink<Self>) -> SimResult<Vec<Shown>> {
        let (stream, missing) = rows.into_parts();
        match stream.error {
            Some(error) => Err(error),
            None => Ok(stream
                .digests
                .into_iter()
                .zip(missing)
                .map(|(digest, missing)| Shown { digest, missing })
                .collect()),
        }
    }

    fn write(&mut self, act: impl FnOnce(&mut dyn ResultSink) -> SimResult<()>) -> SimResult<()> {
        act(self.file).map_err(|error| {
            self.error.get_or_insert(error);
            self.cancel.cancel();
            SimError::Cancelled
        })
    }
}

impl ResultSink for Stream<'_> {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        self.digests.push(Digest::new(info));
        self.write(|file| file.begin(info))
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        if let Some(digest) = self.digests.last_mut() {
            digest.add(row);
        }
        self.write(|file| file.row(row))
    }

    fn end(&mut self) -> SimResult<()> {
        if let Some(digest) = self.digests.last_mut() {
            digest.complete = true;
        }
        self.write(|file| file.end())
    }
}

#[cfg(test)]
mod tests {
    use ohmic_results::{Quantity, Variable};

    use super::*;

    /// A disk with room for one row.
    #[derive(Default)]
    struct Small(usize);

    impl ResultSink for Small {
        fn begin(&mut self, _info: &TableInfo) -> SimResult<()> {
            Ok(())
        }

        fn row(&mut self, _row: &[f64]) -> SimResult<()> {
            self.0 += 1;
            if self.0 > 1 { Err(SimError::Io(std::io::Error::other("full"))) } else { Ok(()) }
        }

        fn end(&mut self) -> SimResult<()> {
            Ok(())
        }
    }

    #[test]
    fn a_full_disk_stops_the_simulation() {
        let (mut disk, cancel) = (Small::default(), CancelToken::default());
        let mut rows = Stream::new(&mut disk, &[], &cancel);
        let time = Variable { name: "time".to_owned(), quantity: Quantity::Time };
        let title = "t".to_owned();
        let info = TableInfo { analysis: "tran", title, complex: false, variables: vec![time] };
        rows.begin(&info).unwrap();
        rows.row(&[0.0]).unwrap();
        assert!(cancel.check().is_ok());
        assert!(matches!(rows.row(&[1.0]), Err(SimError::Cancelled)));
        assert!(cancel.check().is_err());
        let error = Stream::finish(rows).err().unwrap();
        assert!(error.to_string().contains("full"), "{error}");
    }
}
