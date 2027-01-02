//! Result files and data on standard output.

use std::fs::File;
use std::io::{BufWriter, Cursor, IsTerminal, Write};
use std::path::{Path, PathBuf};

use ohmic_base::{SimError, SimResult};
use ohmic_control::is_one_of;
use ohmic_results::{
    Bus, BusSpec, CsvWriter, Openings, Quantity, RawEncoding, RawWriter, ResultSink, Signal, Table,
    TableInfo, Variable, VcdOptions, VcdWriter, analog_columns, touchstone, write_raw_table,
    write_touchstone, write_vcd,
};
use ohmic_session::{NetlistFiles, Save, Session, SourceFile, Variation, replay};

use crate::args::{Common, Format};
use crate::console::Console;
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
        Some("vcd") => Ok(Format::Vcd),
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
    match &common.output {
        Some(path) => Ok(Box::new(BufWriter::new(create(path)?))),
        None => Ok(Box::new(BufWriter::new(std::io::stdout()))),
    }
}

fn create(path: &Path) -> Result<File, Failure> {
    File::create(path).map_err(|error| unwritable(path, &error))
}

pub(crate) fn unwritable(path: &Path, error: &std::io::Error) -> Failure {
    Failure::usage(format!("cannot write `{}`: {error}", path.display()))
}

/// Every file that was read, for [`refuse_inputs`]: those with a place in the messages, and those
/// that `files` gave besides, such as the contents of a memory.
pub(crate) fn inputs(sources: &[SourceFile], files: &dyn NetlistFiles) -> Vec<PathBuf> {
    let sources = sources.iter().map(|source| source.path.clone());
    sources.chain(files.read_so_far()).collect()
}

/// No output may go to a file that was read. To be asked before anything is written.
pub(crate) fn refuse_inputs<'a>(
    outputs: impl IntoIterator<Item = &'a PathBuf>,
    inputs: &[PathBuf],
) -> Result<(), Failure> {
    match outputs.into_iter().find(|path| is_one_of(path, inputs)) {
        Some(path) => Err(Failure::usage(format!(
            "writing `{}` would destroy a file that was read",
            path.display()
        ))),
        None => Ok(()),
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

/// Refuses a VCD file that would have no signals, or more than one table. `transients` is the
/// number of transient analyses at all points.
pub(crate) fn check_vcd(
    console: &mut Console,
    common: &Common,
    session: &Session,
    transients: usize,
) -> Result<(), Failure> {
    if format(common)? != Format::Vcd {
        return if common.analog || !common.bus.is_empty() {
            Err(Failure::usage("`--bus` and `--analog` are for a VCD file"))
        } else {
            Ok(())
        };
    }
    if transients != 1 {
        return Err(Failure::usage(if transients == 0 {
            "the VCD file would be empty because there are no results of `.tran`"
        } else {
            "a VCD file holds only one `.tran` analysis at one point; use .csv or .raw"
        }));
    }
    let info = session.transient_table();
    let columns = vec![Vec::new(); info.variables.len()];
    let empty = Table { info, columns, complete: true, openings: Openings::default() };
    let signals = VcdSignals::new(common, session);
    let check = || VcdWriter::new(&empty, &signals.options(&empty)?).map(|_| ());
    check().map_err(|error| Failure::usage(error.to_string()))?;
    for name in signals.left_out(&empty.info) {
        console.warning(&format!("`{name}` is not in the VCD file, which has only single signals"));
    }
    Ok(())
}

/// What a VCD file shows.
pub(crate) struct VcdSignals {
    /// The buses of the circuit, and those that the user asks for.
    known: Vec<BusSpec>,
    asked: Vec<String>,
    analog: bool,
    saves: Vec<Save>,
}

impl VcdSignals {
    pub(crate) fn new(common: &Common, session: &Session) -> Self {
        let deck = session.deck();
        Self {
            known: deck.buses.clone(),
            asked: common.bus.clone(),
            analog: common.analog,
            saves: deck.saves.clone(),
        }
    }

    /// The saved signals that are no columns, such as differences, if analog ones are asked for.
    fn left_out(&self, info: &TableInfo) -> Vec<&str> {
        let saves = self.saves.iter().filter(|save| save.applies_to(info.requested_as()));
        let is_combined = |name: &&str| {
            Signal::resolve(info, name).is_ok_and(|signal| signal.as_column().is_none())
        };
        saves.map(|save| save.signal.trim()).filter(|_| self.analog).filter(is_combined).collect()
    }

    /// The signals in a table that has every column. The save list only chooses among the analog
    /// ones.
    fn options(&self, table: &Table) -> SimResult<VcdOptions> {
        let info = &table.info;
        let mut buses = Bus::known(&self.known, info);
        for text in &self.asked {
            buses.push(Bus::parse(text, info).map_err(SimError::Request)?);
        }
        let mut analog = if self.analog { analog_columns(info) } else { Vec::new() };
        let saves = self.saves.iter().filter(|save| save.applies_to(info.requested_as()));
        let saved: Vec<&str> = saves.map(|save| save.signal.trim()).collect();
        let takes_all = |name: &&str| name.eq_ignore_ascii_case("all");
        if !saved.is_empty() && !saved.iter().any(takes_all) {
            let column = |name: &&str| Signal::resolve(info, name).ok()?.as_column();
            let kept: Vec<usize> = saved.iter().filter_map(column).collect();
            analog.retain(|column| kept.contains(column));
        }
        Ok(VcdOptions { buses, analog, ..VcdOptions::default() })
    }
}

/// Whether the format takes more than the save list names; see [`DataWriter::write_complete`].
pub(crate) fn needs_every_column(common: &Common) -> Result<bool, Failure> {
    Ok(matches!(format(common)?, Format::Touchstone | Format::Vcd))
}

/// Bytes that are gathered for a file that takes rows.
const GATHERED: usize = 1 << 16;

/// Writes results in one of the data formats: whole tables, or [rows](Self::rows).
pub(crate) enum DataWriter {
    Csv(CsvTables),
    Raw {
        out: Box<dyn Write + Send>,
        encoding: RawEncoding,
    },
    /// A file that takes rows. Their number stands before them, so the writer goes back.
    RawRows(RawWriter<BufWriter<File>>),
    Touchstone(TouchstoneFile),
    Vcd {
        out: Box<dyn Write + Send>,
        signals: VcdSignals,
        written: bool,
    },
}

impl DataWriter {
    /// Creates a writer that takes rows while they are computed. `None` if the format needs whole
    /// tables, or if the output is no ordinary file: in a pipe nothing can go back, and rows on a
    /// terminal would get between the messages.
    pub(crate) fn by_row(common: &Common, format: Format) -> Result<Option<Self>, Failure> {
        let (Some(path), Format::Csv | Format::Raw | Format::RawAscii) = (&common.output, format)
        else {
            return Ok(None);
        };
        // Not opened to find out, because the reader of a pipe would take that for its end.
        if path.metadata().is_ok_and(|found| !found.is_file()) {
            return Ok(None);
        }
        let file = BufWriter::with_capacity(GATHERED, create(path)?);
        Ok(Some(match format {
            Format::Csv => Self::Csv(CsvTables::new(Box::new(file))),
            Format::Raw => Self::RawRows(RawWriter::new(file, RawEncoding::Binary)),
            _ => Self::RawRows(RawWriter::new(file, RawEncoding::Ascii)),
        }))
    }

    /// Takes the rows of a run with a single point, for the formats that can.
    pub(crate) fn rows(&mut self) -> Option<&mut dyn ResultSink> {
        match self {
            Self::Csv(csv) => Some(csv),
            Self::RawRows(raw) => Some(raw),
            _ => None,
        }
    }

    /// Creates the writer for `format`, or `None` when it is text.
    pub(crate) fn create(
        common: &Common,
        format: Format,
        session: &Session,
    ) -> Result<Option<Self>, Failure> {
        let encoding = match format {
            Format::Table => return Ok(None),
            Format::Csv => return Ok(Some(Self::Csv(CsvTables::new(open(common)?)))),
            Format::Raw => RawEncoding::Binary,
            Format::RawAscii => RawEncoding::Ascii,
            Format::Vcd => {
                let signals = VcdSignals::new(common, session);
                return Ok(Some(Self::Vcd { out: open(common)?, signals, written: false }));
            }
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
            Self::Csv(csv) if sweep => replay(&with_point(table, index, variation), csv),
            Self::Csv(csv) => replay(table, csv),
            Self::RawRows(raw) => replay(table, raw),
            // These formats need every column; see `write_complete`.
            Self::Touchstone(_) | Self::Vcd { .. } => Ok(()),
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
            Self::Vcd { out, signals, written } if table.info.analysis == "tran" => {
                *written = true;
                write_vcd(table, &signals.options(table)?, out)
            }
            _ => Ok(()),
        }
    }

    /// Writes what is still held back.
    pub(crate) fn finish(&mut self) -> SimResult<()> {
        match self {
            Self::Csv(csv) => csv.finish(),
            Self::Raw { out, .. } => Ok(out.flush()?),
            Self::RawRows(raw) => raw.finish(),
            Self::Touchstone(file) => file.finish(),
            Self::Vcd { written: false, .. } => {
                let message = "the VCD file is empty because there are no results of `.tran`";
                Err(SimError::Request(message.to_owned()))
            }
            Self::Vcd { out, .. } => Ok(out.flush()?),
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
    fn new(out: Box<dyn Write + Send>) -> Self {
        Self { writer: CsvWriter::new(out), current: None }
    }

    fn finish(&mut self) -> SimResult<()> {
        if self.current.take().is_some() { self.writer.end() } else { Ok(()) }
    }
}

impl ResultSink for CsvTables {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        let same = |(analysis, columns): &(&str, Vec<Variable>)| {
            *analysis == info.analysis && *columns == info.variables
        };
        if !self.current.as_ref().is_some_and(same) {
            self.finish()?;
            self.writer.begin(info)?;
            self.current = Some((info.analysis, info.variables.clone()));
        }
        Ok(())
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        self.writer.row(row)
    }

    /// The next table may go on with this one.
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
    Table { info, columns, complete: table.complete, openings: Openings::default() }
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
            openings: Openings::default(),
        }
    }

    #[test]
    fn a_sweep_shares_one_header_in_csv() {
        let shared = Shared::default();
        let writer = CsvTables::new(Box::new(shared.clone()));
        let mut data = DataWriter::Csv(writer);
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
