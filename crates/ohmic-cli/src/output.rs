//! Result files and data on standard output.

use std::fs::File;
use std::io::{BufWriter, Cursor, IsTerminal, Write};
use std::path::Path;

use ohmic_base::{SimError, SimResult};
use ohmic_results::{
    CsvWriter, Quantity, RawEncoding, RawWriter, ResultSink, Table, Variable, touchstone,
    write_raw_table, write_touchstone,
};
use ohmic_session::{Variation, replay};

use crate::args::{Common, Format};
use crate::failure::Failure;

/// Decides the format: an explicit one, else the file extension, else text.
pub(crate) fn format(common: &Common) -> Result<Format, Failure> {
    if let Some(format) = common.format {
        return Ok(format);
    }
    let Some(path) = &common.output else { return Ok(Format::Table) };
    let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase());
    match extension.as_deref() {
        Some("csv") => Ok(Format::Csv),
        Some("raw") => Ok(Format::Raw),
        Some("txt") => Ok(Format::Table),
        Some(extension) if ports_in(extension).is_some() => Ok(Format::Touchstone),
        _ => Err(Failure::usage(format!(
            "cannot tell the format of `{}` from its extension; add --format",
            path.display()
        ))),
    }
}

/// The number of ports in an extension such as `s2p`.
fn ports_in(extension: &str) -> Option<usize> {
    extension.strip_prefix('s')?.strip_suffix('p')?.parse().ok()
}

/// Opens the output file, or standard output when none is named.
pub(crate) fn open(common: &Common) -> Result<Box<dyn Write + Send>, Failure> {
    let Some(path) = &common.output else {
        return Ok(Box::new(BufWriter::new(std::io::stdout())));
    };
    if same_file(path, &common.deck) {
        let message = format!("writing `{}` would destroy the netlist", path.display());
        return Err(Failure::usage(message));
    }
    match File::create(path) {
        Ok(file) => Ok(Box::new(BufWriter::new(file))),
        Err(error) => Err(Failure::usage(format!("cannot write `{}`: {error}", path.display()))),
    }
}

/// Refuses a Touchstone file for anything but one table of S-parameters, the
/// only thing the format has room for. `tables` is their number.
pub(crate) fn check_touchstone(common: &Common, tables: usize) -> Result<(), Failure> {
    if format(common)? != Format::Touchstone || tables == 1 {
        return Ok(());
    }
    Err(Failure::usage(if tables == 0 {
        "the Touchstone file would be empty because there are no results of `.sp`"
    } else {
        "a Touchstone file holds only one `.sp` analysis at one point; use .csv or .raw"
    }))
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// Writes whole tables in one of the data formats.
pub(crate) enum DataWriter {
    Csv(CsvTables),
    Raw { out: Box<dyn Write + Send>, encoding: RawEncoding },
    Touchstone(TouchstoneFile),
}

impl DataWriter {
    /// Creates the writer for `format`, or `None` when it is text.
    pub(crate) fn create(common: &Common, format: Format) -> Result<Option<Self>, Failure> {
        let encoding = match format {
            Format::Table => return Ok(None),
            Format::Csv => {
                return Ok(Some(Self::Csv(CsvTables {
                    writer: CsvWriter::new(open(common)?),
                    current: None,
                })));
            }
            Format::Raw => RawEncoding::Binary,
            Format::RawAscii => RawEncoding::Ascii,
            Format::Touchstone => return Ok(Some(Self::Touchstone(TouchstoneFile::new(common)?))),
        };
        if format == Format::Raw && common.output.is_none() && std::io::stdout().is_terminal() {
            let message = "a raw file is binary; name a file with --output or use raw-ascii";
            return Err(Failure::usage(message));
        }
        Ok(Some(Self::Raw { out: open(common)?, encoding }))
    }

    /// Writes one table. `index` and `variation` identify the point of a
    /// sweep; a run without one passes the nominal variation.
    pub(crate) fn write(
        &mut self,
        table: &Table,
        index: usize,
        variation: &Variation,
        sweep: bool,
    ) -> SimResult<()> {
        match self {
            Self::Csv(csv) if sweep => csv.write(&with_point(table, index, variation)),
            Self::Csv(csv) => csv.write(table),
            // This format needs every column; see `write_complete`.
            Self::Touchstone(_) => Ok(()),
            Self::Raw { out, encoding: RawEncoding::Binary } if !sweep => {
                write_raw_table(out, table)
            }
            Self::Raw { out, encoding } => {
                // The writer goes back to fill in the number of points, which
                // a pipe cannot do, so each table is put together in memory.
                let mut memory = Cursor::new(Vec::new());
                let mut raw = RawWriter::new(&mut memory, *encoding);
                if sweep && !variation.is_nominal() {
                    let mut table = table.clone();
                    table.info.title += &format!(" [{variation}]");
                    replay(&table, &mut raw)?;
                } else {
                    replay(table, &mut raw)?;
                }
                drop(raw);
                Ok(out.write_all(memory.get_ref())?)
            }
        }
    }

    /// Writes one table from which the save list has taken nothing away, for
    /// the formats that need all of it.
    pub(crate) fn write_complete(&mut self, table: &Table) -> SimResult<()> {
        match self {
            Self::Touchstone(file) if table.info.analysis == "sp" => file.write(table),
            _ => Ok(()),
        }
    }

    /// Writes what is still held back.
    pub(crate) fn finish(&mut self) -> SimResult<()> {
        match self {
            Self::Csv(csv) => csv.finish(),
            Self::Raw { out, .. } => Ok(out.flush()?),
            Self::Touchstone(file) => file.finish(),
        }
    }
}

/// The S-parameters of one `.sp` analysis at one point; the format has no
/// place for more.
pub(crate) struct TouchstoneFile {
    out: Box<dyn Write + Send>,
    /// The number of ports the file name promises.
    ports: Option<usize>,
    written: bool,
}

impl TouchstoneFile {
    fn new(common: &Common) -> Result<Self, Failure> {
        let extension = common.output.as_ref().and_then(|path| path.extension());
        let ports = extension.and_then(|e| ports_in(&e.to_string_lossy().to_lowercase()));
        Ok(Self { out: open(common)?, ports, written: false })
    }

    fn write(&mut self, table: &Table) -> SimResult<()> {
        let reject = |message: String| Err(SimError::Request(message));
        if self.written {
            return reject("a Touchstone file holds only one `.sp` analysis at one point".into());
        }
        let found = touchstone::port_count(table);
        if let Some(ports) = self.ports.filter(|ports| *ports != found) {
            return reject(format!(
                "the extension `.s{ports}p` stands for {ports} ports, but the circuit has {found}"
            ));
        }
        self.written = true;
        write_touchstone(table, &mut self.out)
    }

    fn finish(&mut self) -> SimResult<()> {
        if !self.written {
            let message = "the Touchstone file is empty because there are no results of `.sp`";
            return Err(SimError::Request(message.to_owned()));
        }
        Ok(self.out.flush()?)
    }
}

/// Tables as CSV. Consecutive tables of one kind with the same columns share one header,
/// so a sweep of one analysis is a single table that other programs can read.
pub(crate) struct CsvTables {
    writer: CsvWriter<Box<dyn Write + Send>>,
    /// The analysis and the columns of the table being written.
    current: Option<(&'static str, Vec<Variable>)>,
}

impl CsvTables {
    fn write(&mut self, table: &Table) -> SimResult<()> {
        let same = |(analysis, columns): &(&str, Vec<Variable>)| {
            *analysis == table.info.analysis && *columns == table.info.variables
        };
        if !self.current.as_ref().is_some_and(same) {
            self.finish()?;
            self.writer.begin(&table.info)?;
            self.current = Some((table.info.analysis, table.info.variables.clone()));
        }
        replay(table, &mut RowsOnly(&mut self.writer))
    }

    fn finish(&mut self) -> SimResult<()> {
        if self.current.take().is_some() { self.writer.end() } else { Ok(()) }
    }
}

/// Forwards rows and hides where tables start and end.
struct RowsOnly<'a>(&'a mut dyn ResultSink);

impl ResultSink for RowsOnly<'_> {
    fn begin(&mut self, _info: &ohmic_results::TableInfo) -> SimResult<()> {
        Ok(())
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        self.0.row(row)
    }

    fn end(&mut self) -> SimResult<()> {
        Ok(())
    }
}

/// Puts the point number and the varied values in front of the columns.
/// Complex columns are split first, because the added ones are real.
fn with_point(table: &Table, index: usize, variation: &Variation) -> Table {
    let constant = |name: &str, value: f64| {
        let variable = Variable { name: name.to_owned(), quantity: Quantity::Other };
        (variable, vec![value; table.rows()])
    };
    let mut columns = vec![constant("point", (index + 1) as f64)];
    columns.extend(variation.values().map(|(name, value)| constant(&name, value)));
    for (position, (variable, values)) in
        table.info.variables.iter().zip(&table.columns).enumerate()
    {
        if !table.info.complex {
            columns.push((variable.clone(), values.clone()));
            continue;
        }
        let half = |offset: usize| values.iter().skip(offset).step_by(2).copied().collect();
        if position == 0 && table.info.has_scale() {
            columns.push((variable.clone(), half(0)));
            continue;
        }
        for (offset, part) in ["re", "im"].into_iter().enumerate() {
            let name = format!("{part}({})", variable.name);
            columns.push((Variable { name, quantity: variable.quantity }, half(offset)));
        }
    }
    let (variables, columns) = columns.into_iter().unzip();
    let info = ohmic_results::TableInfo { variables, complex: false, ..table.info.clone() };
    Table { info, columns, complete: table.complete }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use ohmic_results::TableInfo;

    use super::*;

    #[derive(Clone, Default)]
    struct Shared(Arc<Mutex<Vec<u8>>>);

    impl Write for Shared {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(bytes)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn ac(value: f64) -> Table {
        let variable = |name: &str| Variable { name: name.to_owned(), quantity: Quantity::Other };
        Table {
            info: TableInfo {
                analysis: "ac",
                title: "t".to_owned(),
                complex: true,
                variables: vec![variable("frequency"), variable("v(a)")],
            },
            columns: vec![vec![10.0, 0.0], vec![value, -1.0]],
            complete: true,
        }
    }

    #[test]
    fn a_sweep_shares_one_header_in_csv() {
        let shared = Shared::default();
        let writer = CsvWriter::new(Box::new(shared.clone()) as Box<dyn Write + Send>);
        let mut data = DataWriter::Csv(CsvTables { writer, current: None });
        for (index, r) in [1e3, 2e3].into_iter().enumerate() {
            let variation = Variation::of_parameters(vec![("r".to_owned(), r)]);
            data.write(&ac(0.5 * r), index, &variation, true).unwrap();
        }
        data.write(&ac(7.0), 0, &Variation::default(), false).unwrap();
        data.finish().unwrap();
        let text = String::from_utf8(shared.0.lock().unwrap().clone()).unwrap();
        assert_eq!(
            text,
            "point,r,frequency,re(v(a)),im(v(a))\n\
             1.0,1000.0,10.0,500.0,-1.0\n\
             2.0,2000.0,10.0,1000.0,-1.0\n\
             \nfrequency,re(v(a)),im(v(a))\n10.0,7.0,-1.0\n"
        );
    }
}
