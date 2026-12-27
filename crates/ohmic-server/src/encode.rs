//! Writes tables piece by piece, as fast as the client takes them. A large
//! result is therefore never put together in memory.

use std::io::{Error, Seek, SeekFrom, Write};
use std::sync::{Arc, Mutex};

use ohmic_base::SimResult;
use ohmic_results::{
    CsvWriter, FilterSink, Missing, Part, RawEncoding, RawWriter, ResultSink, Signal, Table,
    VcdOptions, VcdWriter,
};
use serde::{Deserialize, Serialize};

use crate::job::lock;

/// Bytes after which a piece is sent.
const PIECE: usize = 64 << 10;
/// Numbers of one JSON column that are written in one go.
const RUN: usize = 4096;

/// How a table is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Format {
    #[default]
    Json,
    Csv,
    /// The binary format of ngspice.
    Raw,
    /// A value change dump.
    Vcd,
}

impl Format {
    pub(crate) const fn content_type(self) -> &'static str {
        match self {
            Self::Json => "application/json",
            Self::Csv => "text/csv; charset=utf-8",
            Self::Raw => "application/octet-stream",
            Self::Vcd => "text/plain; charset=utf-8",
        }
    }
}

/// The rows of a table to write.
pub(crate) struct Selected {
    pub(crate) table: Arc<Table>,
    /// All signals when empty.
    pub(crate) names: Vec<String>,
    pub(crate) signals: Vec<Signal>,
    /// All rows when absent.
    pub(crate) rows: Option<Vec<usize>>,
    /// What to write as the title.
    pub(crate) title: String,
}

impl Selected {
    fn count(&self) -> usize {
        self.rows.as_ref().map_or_else(|| self.table.rows(), Vec::len)
    }

    fn row(&self, index: usize) -> usize {
        self.rows.as_ref().map_or(index, |rows| rows[index])
    }
}

/// Something that gives text or bytes in pieces until it is done.
pub(crate) trait Pieces: Send {
    /// The next piece, or `None` at the end.
    fn next(&mut self) -> SimResult<Option<Vec<u8>>>;
}

/// Starts to write `selected`.
pub(crate) fn pieces(selected: Selected, format: Format) -> SimResult<Box<dyn Pieces>> {
    let buffer = Buffer::default();
    let sink: Box<dyn ResultSink> = match format {
        Format::Vcd => return dump(selected.table, &VcdOptions::default()),
        Format::Json => {
            return Ok(Box::new(JsonPieces { selected, column: 0, at: 0, done: false }));
        }
        Format::Csv => Box::new(CsvWriter::new(buffer.clone())),
        Format::Raw => {
            let rows = selected.count() as u64;
            Box::new(RawWriter::new(buffer.clone(), RawEncoding::Binary).announcing(rows))
        }
    };
    let names =
        if selected.names.is_empty() { vec!["all".to_owned()] } else { selected.names.clone() };
    let mut sink = FilterSink::new(sink, names, Missing::Fail);
    let mut info = selected.table.info.clone();
    info.title.clone_from(&selected.title);
    sink.begin(&info)?;
    Ok(Box::new(RowPieces { selected, sink, buffer, at: 0, done: false }))
}

/// Starts to write a value change dump.
pub(crate) fn dump(table: Arc<Table>, options: &VcdOptions) -> SimResult<Box<dyn Pieces>> {
    let writer = VcdWriter::new(&table, options)?;
    Ok(Box::new(DumpPieces { table, writer }))
}

struct DumpPieces {
    table: Arc<Table>,
    writer: VcdWriter,
}

impl Pieces for DumpPieces {
    fn next(&mut self) -> SimResult<Option<Vec<u8>>> {
        Ok(self.writer.next_piece(&self.table).map(String::into_bytes))
    }
}

/// Bytes on their way from a writer to the client.
#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Pending>>);

#[derive(Default)]
struct Pending {
    bytes: Vec<u8>,
    /// Bytes that were sent already.
    sent: u64,
}

impl Buffer {
    fn len(&self) -> usize {
        lock(&self.0).bytes.len()
    }

    fn take(&self) -> Vec<u8> {
        let mut pending = lock(&self.0);
        pending.sent += pending.bytes.len() as u64;
        std::mem::take(&mut pending.bytes)
    }
}

impl Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        lock(&self.0).bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Only tells the position: what was sent cannot be changed.
impl Seek for Buffer {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        match to {
            SeekFrom::Current(0) => {
                let pending = lock(&self.0);
                Ok(pending.sent + pending.bytes.len() as u64)
            }
            _ => Err(Error::other("the output cannot go back")),
        }
    }
}

/// Formats made of rows.
struct RowPieces {
    selected: Selected,
    sink: FilterSink<Box<dyn ResultSink>>,
    buffer: Buffer,
    at: usize,
    done: bool,
}

impl Pieces for RowPieces {
    fn next(&mut self) -> SimResult<Option<Vec<u8>>> {
        if self.done {
            return Ok(None);
        }
        let table = &self.selected.table;
        let width = table.info.values_per_cell();
        let mut row = Vec::with_capacity(table.info.row_len());
        while self.at < self.selected.count() && self.buffer.len() < PIECE {
            let index = self.selected.row(self.at);
            row.clear();
            for column in &table.columns {
                row.extend_from_slice(&column[index * width..(index + 1) * width]);
            }
            self.sink.row(&row)?;
            self.at += 1;
        }
        if self.at == self.selected.count() {
            self.sink.end()?;
            self.done = true;
        }
        Ok(Some(self.buffer.take()))
    }
}

/// What comes before the numbers of a JSON table.
#[derive(Serialize)]
struct Head<'a> {
    analysis: &'a str,
    title: &'a str,
    complete: bool,
    /// Whether the first column is the horizontal axis.
    has_scale: bool,
    /// Rows of the whole table, and in this answer.
    total_rows: usize,
    rows: usize,
}

/// JSON, one column after the other.
struct JsonPieces {
    selected: Selected,
    /// The number of the run of values, which counts both parts of a column.
    column: usize,
    at: usize,
    done: bool,
}

impl Pieces for JsonPieces {
    fn next(&mut self) -> SimResult<Option<Vec<u8>>> {
        if self.done {
            return Ok(None);
        }
        let mut out = Vec::new();
        if self.column == 0 && self.at == 0 {
            self.head(&mut out)?;
        }
        while out.len() < PIECE && !self.done {
            self.run(&mut out)?;
        }
        Ok(Some(out))
    }
}

impl JsonPieces {
    fn head(&self, out: &mut Vec<u8>) -> SimResult<()> {
        let Selected { table, title, .. } = &self.selected;
        let head = Head {
            analysis: table.info.analysis,
            title,
            complete: table.complete,
            has_scale: table.info.has_scale(),
            total_rows: table.rows(),
            rows: self.selected.count(),
        };
        serde_json::to_writer(&mut *out, &head).map_err(Error::from)?;
        // The columns continue the object.
        out.pop();
        out.extend_from_slice(b",\"columns\":[");
        Ok(())
    }

    /// Writes the next numbers of the present column.
    fn run(&mut self, out: &mut Vec<u8>) -> SimResult<()> {
        let Some(signal) = self.selected.signals.get(self.column / 2) else {
            out.extend_from_slice(b"]}");
            self.done = true;
            return Ok(());
        };
        let info = &self.selected.table.info;
        let imaginary = self.column % 2 == 1;
        if self.at == 0 {
            if imaginary {
                out.extend_from_slice(b",\"imaginary\":[");
            } else {
                out.extend_from_slice(if self.column == 0 { b"" } else { b"," });
                column_head(signal, out)?;
            }
        }
        let count = self.selected.count();
        let end = (self.at + RUN).min(count);
        for index in self.at..end {
            if index > 0 {
                out.push(b',');
            }
            number(value(&self.selected.table, signal, self.selected.row(index), imaginary), out)?;
        }
        self.at = end;
        if end == count {
            out.push(b']');
            self.at = 0;
            let is_scale = self.column == 0 && info.has_scale();
            let has_parts = info.complex && signal.part == Part::Native && !is_scale;
            self.column += if has_parts || imaginary { 1 } else { 2 };
            if !has_parts || imaginary {
                out.push(b'}');
            }
        }
        Ok(())
    }
}

fn column_head(signal: &Signal, out: &mut Vec<u8>) -> SimResult<()> {
    let head = ColumnInfo::of(signal);
    serde_json::to_writer(&mut *out, &head).map_err(Error::from)?;
    out.pop();
    out.extend_from_slice(b",\"values\":[");
    Ok(())
}

/// What a column measures.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct ColumnInfo {
    name: String,
    unit: &'static str,
}

impl ColumnInfo {
    pub(crate) fn of(signal: &Signal) -> Self {
        let unit = match signal.part {
            Part::Decibel => "dB",
            Part::Phase => "rad",
            _ => signal.variable.quantity.unit(),
        };
        Self { name: signal.variable.name.clone(), unit }
    }
}

/// One number of a signal.
pub(crate) fn value(table: &Table, signal: &Signal, row: usize, imaginary: bool) -> f64 {
    signal.in_table(table, row)[usize::from(imaginary)]
}

/// Writes a number that reads back exactly. JSON has no infinity or NaN.
fn number(value: f64, out: &mut Vec<u8>) -> SimResult<()> {
    if value.is_finite() {
        write!(out, "{value:?}")?
    } else {
        out.extend_from_slice(b"null")
    }
    Ok(())
}
