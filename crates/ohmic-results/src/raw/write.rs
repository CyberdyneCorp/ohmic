//! Streaming raw-file writer.

use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

use ohmic_base::{SimError, SimResult};

use super::{plot_name, type_name};
use crate::{Quantity, ResultSink, Table, TableInfo, Variable};

/// Width of the field that holds the point count until it is known. Every
/// 64-bit count fits.
const COUNT_WIDTH: usize = 20;

/// How the values of a raw file are stored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RawEncoding {
    /// Little-endian 64-bit floats.
    #[default]
    Binary,
    /// Decimal text with 17 significant digits, which reads back exactly.
    Ascii,
}

/// Bytes that [`write_raw_table`] puts together before it writes them.
const BLOCK: usize = 1 << 18;

/// Writes a finished table in binary. Its length is known, so this needs no
/// output that can go back, unlike [`RawWriter`], and it copies nothing twice.
pub fn write_raw_table(out: &mut dyn Write, table: &Table) -> SimResult<()> {
    let (before_count, after_count) = header(&table.info, RawEncoding::Binary)?;
    write!(out, "{before_count}{:<COUNT_WIDTH$}{after_count}", table.rows())?;
    let width = table.info.values_per_cell();
    let row_size = table.columns.len() * width * size_of::<f64>();
    let rows = (BLOCK / row_size).max(1);
    let mut block = vec![0; rows * row_size];
    for start in (0..table.rows()).step_by(rows) {
        let count = rows.min(table.rows() - start);
        for (index, column) in table.columns.iter().enumerate() {
            // Column by column, because each one is a run of memory.
            let cells = column[start * width..(start + count) * width].chunks_exact(width);
            let at = index * width * size_of::<f64>();
            for (row, cell) in block.chunks_exact_mut(row_size).zip(cells) {
                for (bytes, value) in row[at..].as_chunks_mut().0.iter_mut().zip(cell) {
                    *bytes = value.to_le_bytes();
                }
            }
        }
        out.write_all(&block[..count * row_size])?;
    }
    Ok(())
}

/// Where the open table keeps its point count.
struct OpenTable {
    info: TableInfo,
    count_at: u64,
    rows: u64,
}

/// Writes tables to a raw file that ngspice can load, while an analysis runs.
///
/// Several tables in a row become several plots. The point count is only known
/// at the end, so the writer goes back to fill it in: when the table ends, on
/// [`finish`](Self::finish), and when dropped. A partial result is therefore
/// readable after a failed analysis too, but only `finish` reports errors.
pub struct RawWriter<W: Write + Seek> {
    out: W,
    encoding: RawEncoding,
    table: Option<OpenTable>,
    buffer: Vec<u8>,
    /// The rows every table is said to have until its end.
    announced: u64,
}

impl RawWriter<BufWriter<std::fs::File>> {
    /// Creates the file at `path`, replacing one that exists.
    pub fn create(path: &Path, encoding: RawEncoding) -> SimResult<Self> {
        Ok(Self::new(BufWriter::new(std::fs::File::create(path)?), encoding))
    }
}

impl<W: Write + Seek> RawWriter<W> {
    /// Creates a writer. Give it a buffered output: it writes row by row.
    pub const fn new(out: W, encoding: RawEncoding) -> Self {
        Self { out, encoding, table: None, buffer: Vec::new(), announced: 0 }
    }

    /// Announces how many rows the tables will have. When that turns out to be
    /// right the writer never goes back, so the output can be sent on at once.
    #[must_use]
    pub const fn announcing(mut self, rows: u64) -> Self {
        self.announced = rows;
        self
    }

    /// Fills in the point count of a table that did not end and writes out
    /// everything that is still buffered.
    pub fn finish(&mut self) -> SimResult<()> {
        if let Some(table) = self.table.take()
            && table.rows != self.announced
        {
            let end = self.out.stream_position()?;
            self.out.seek(SeekFrom::Start(table.count_at))?;
            write!(self.out, "{:<COUNT_WIDTH$}", table.rows)?;
            self.out.seek(SeekFrom::Start(end))?;
        }
        Ok(self.out.flush()?)
    }

    fn encode_row(&mut self, row: &[f64], number: u64, complex: bool) -> std::io::Result<()> {
        match self.encoding {
            RawEncoding::Binary => {
                self.buffer.resize(size_of_val(row), 0);
                for (bytes, value) in self.buffer.as_chunks_mut().0.iter_mut().zip(row) {
                    *bytes = value.to_le_bytes();
                }
            }
            RawEncoding::Ascii => {
                self.buffer.clear();
                write!(self.buffer, " {number}")?;
                for cell in row.chunks(if complex { 2 } else { 1 }) {
                    write!(self.buffer, "\t{:.16e}", cell[0])?;
                    if let Some(im) = cell.get(1) {
                        write!(self.buffer, ",{im:.16e}")?;
                    }
                    self.buffer.push(b'\n');
                }
                self.buffer.push(b'\n');
            }
        }
        self.out.write_all(&self.buffer)
    }
}

impl<W: Write + Seek + Send> ResultSink for RawWriter<W> {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        self.finish()?;
        let (before_count, after_count) = header(info, self.encoding)?;
        self.out.write_all(before_count.as_bytes())?;
        let count_at = self.out.stream_position()?;
        write!(self.out, "{:<COUNT_WIDTH$}", self.announced)?;
        self.out.write_all(after_count.as_bytes())?;
        self.table = Some(OpenTable { info: info.clone(), count_at, rows: 0 });
        Ok(())
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        let Some(table) = &mut self.table else {
            return Err(SimError::Request("a row arrived before its table".into()));
        };
        table.info.check_row(row)?;
        let (number, complex) = (table.rows, table.info.complex);
        self.encode_row(row, number, complex)?;
        if let Some(table) = &mut self.table {
            table.rows += 1;
        }
        Ok(())
    }

    fn end(&mut self) -> SimResult<()> {
        self.finish()
    }
}

impl<W: Write + Seek> Drop for RawWriter<W> {
    fn drop(&mut self) {
        // Nobody can receive an error here; `finish` is the way to see it.
        let _ = self.finish();
    }
}

/// The name and the kind of a column by the rules of ngspice, so that programs which know its
/// files find what they look for: a device in a subcircuit has its letter in front of the path,
/// as in `i(v.x1.v1)`, and the current of one is `i(@m.x1.m1[id])`.
fn known_name(variable: &Variable) -> (String, Quantity) {
    let Variable { name, quantity } = variable;
    if let Some((function, element)) = name.strip_suffix(')').and_then(|name| name.split_once('('))
        && matches!(function, "i" | "I")
        && !element.contains(['@', '(', ')'])
    {
        return (format!("{function}({})", with_letter(element)), *quantity);
    }
    let parts = name.strip_prefix('@').and_then(|name| name.strip_suffix(']')?.rsplit_once('['));
    let Some((device, wanted)) = parts else { return (name.clone(), *quantity) };
    let name = format!("@{}[{wanted}]", with_letter(device));
    match wanted.chars().next() {
        _ if wanted.contains([']', '@']) => (variable.name.clone(), *quantity),
        Some('i') => (format!("i({name})"), Quantity::Current),
        Some('v') => (format!("v({name})"), Quantity::Voltage),
        _ if wanted == "current" => (format!("i({name})"), Quantity::Current),
        _ => (name, *quantity),
    }
}

/// `x1.r1` as `r.x1.r1`. Every path starts with an instance `x`, unlike a name such as `r1.a`.
fn with_letter(name: &str) -> String {
    let Some((path, own)) = name.rsplit_once('.') else { return name.to_owned() };
    let Some(letter) = own.chars().next() else { return name.to_owned() };
    if path.starts_with(['x', 'X']) { format!("{letter}.{name}") } else { name.to_owned() }
}

/// The header text before and after the point count.
fn header(info: &TableInfo, encoding: RawEncoding) -> SimResult<(String, String)> {
    let one_line = |text: &str| text.replace(['\n', '\r'], " ");
    if info.variables.is_empty() {
        return Err(SimError::Request("a raw file needs at least one variable".into()));
    }
    let before = format!(
        "Title: {}\nPlotname: {}\nFlags: {}\nNo. Variables: {}\nNo. Points: ",
        one_line(&info.title),
        one_line(plot_name(info.analysis)),
        if info.complex { "complex" } else { "real" },
        info.variables.len()
    );
    let mut after = String::from("\nVariables:\n");
    for (index, variable) in info.variables.iter().enumerate() {
        let (name, measured) = known_name(variable);
        if name.is_empty() || name.contains(char::is_whitespace) {
            let message = format!("a raw file cannot hold a variable named `{name}`");
            return Err(SimError::Request(message));
        }
        let is_scale = index == 0 && info.has_scale();
        let kind = type_name(measured, is_scale);
        // ngspice marks a frequency scale for plotting on a logarithmic axis.
        let grid =
            if is_scale && variable.quantity == Quantity::Frequency { "\tgrid=3" } else { "" };
        after += &format!("\t{index}\t{name}\t{kind}{grid}\n");
    }
    after += match encoding {
        RawEncoding::Binary => "Binary:\n",
        RawEncoding::Ascii => "Values:\n",
    };
    Ok((before, after))
}
