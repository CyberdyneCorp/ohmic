//! Raw-file reader. It never trusts a count in the header: memory grows only
//! with data that is really there.

use std::io::{BufRead, Read};

use super::{RawError, analysis_name, quantity};
use crate::{Openings, Quantity, Table, TableInfo, Variable};

/// The longest header line and the longest number that are accepted.
const LINE_LIMIT: u64 = 1 << 20;
const TOKEN_LIMIT: usize = 512;

/// What the header says about a column besides its name and quantity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawVariable {
    /// The type as written, such as `voltage` or `power`.
    pub type_name: String,
    /// Plot hints as written, such as `grid=3`.
    pub attributes: Vec<String>,
}

/// One plot of a raw file.
#[derive(Clone, Debug, PartialEq)]
pub struct RawPlot {
    /// The kind of plot as written, such as `Transient Analysis`.
    pub plot_name: String,
    /// The date line, if there is one.
    pub date: Option<String>,
    /// `Command:` lines. The first usually names the program that wrote the file.
    pub commands: Vec<String>,
    /// `Option:` lines.
    pub options: Vec<String>,
    /// Lengths of nested sweeps, outermost first. Empty for a plain table.
    pub dimensions: Vec<u64>,
    /// More about each column, in the order of the table's variables.
    pub variables: Vec<RawVariable>,
    /// The values. A plot of unknown kind has the analysis
    /// [`UNKNOWN_ANALYSIS`](super::UNKNOWN_ANALYSIS).
    pub table: Table,
}

/// Reads every plot of an ngspice raw file, binary or ASCII.
///
/// Damaged, truncated or unsupported files give an error, never a partial
/// result. Binary values are taken as little-endian.
pub fn read_raw(input: impl BufRead) -> Result<Vec<RawPlot>, RawError> {
    let mut source = Source { input, offset: 0 };
    let mut plots = Vec::new();
    while let Some(plot) = read_plot(&mut source)? {
        plots.push(plot);
    }
    if plots.is_empty() {
        return Err(source.error("it is empty"));
    }
    Ok(plots)
}

/// Input that knows how far it was read.
struct Source<R> {
    input: R,
    offset: u64,
}

impl<R: BufRead> Source<R> {
    fn error(&self, message: impl Into<String>) -> RawError {
        RawError::Format { offset: self.offset, message: message.into() }
    }

    /// The next line without its end, or `None` at the end of the file.
    fn line(&mut self) -> Result<Option<String>, RawError> {
        let mut bytes = Vec::new();
        self.input.by_ref().take(LINE_LIMIT).read_until(b'\n', &mut bytes)?;
        self.offset += bytes.len() as u64;
        if bytes.is_empty() {
            return Ok(None);
        }
        if bytes.len() as u64 == LINE_LIMIT {
            return Err(self.error("a header line is too long"));
        }
        if bytes.contains(&0) {
            return Err(self.error("the header is not plain text; UTF-16 files are not supported"));
        }
        Ok(Some(String::from_utf8_lossy(&bytes).trim_end_matches(['\n', '\r']).to_owned()))
    }

    fn bytes(&mut self, buffer: &mut [u8], point: u64) -> Result<(), RawError> {
        self.input.read_exact(buffer).map_err(|error| match error.kind() {
            std::io::ErrorKind::UnexpectedEof => {
                self.error(format!("the file ends within point {point}"))
            }
            _ => RawError::Io(error),
        })?;
        self.offset += buffer.len() as u64;
        Ok(())
    }

    /// The next piece of text between spaces and commas; empty at the end.
    fn token(&mut self) -> Result<String, RawError> {
        let mut token = Vec::new();
        loop {
            let available = self.input.fill_buf()?;
            let Some(&byte) = available.first() else {
                if token.is_empty() {
                    break;
                }
                // A number that ends with the file may have lost its last digits.
                return Err(self.error("the file ends within a number"));
            };
            let separator = byte.is_ascii_whitespace() || byte == b',';
            if separator && !token.is_empty() {
                break;
            }
            self.input.consume(1);
            self.offset += 1;
            if !separator {
                token.push(byte);
            }
            if token.len() > TOKEN_LIMIT {
                return Err(self.error("a number is too long"));
            }
        }
        Ok(String::from_utf8_lossy(&token).into_owned())
    }
}

/// Header lines collected so far.
#[derive(Default)]
struct Header {
    title: String,
    date: Option<String>,
    plot_name: Option<String>,
    commands: Vec<String>,
    options: Vec<String>,
    complex: bool,
    unpadded: bool,
    variables: Option<u64>,
    points: Option<u64>,
    dimensions: Vec<u64>,
    columns: Vec<(Variable, RawVariable)>,
}

fn read_plot<R: BufRead>(source: &mut Source<R>) -> Result<Option<RawPlot>, RawError> {
    let mut header = Header::default();
    let mut started = false;
    loop {
        let Some(line) = source.line()? else {
            return if started {
                Err(source.error("the file ends within a header"))
            } else {
                Ok(None)
            };
        };
        // Blank lines separate the points of ASCII data and may follow the last.
        if line.trim().is_empty() {
            continue;
        }
        started = true;
        let Some((key, value)) = line.split_once(':') else {
            return Err(source.error(format!("unexpected line `{}`", shorten(&line))));
        };
        match key.trim().to_ascii_lowercase().as_str() {
            "variables" => read_variables(source, &mut header, value)?,
            "binary" => return finish_plot(source, header, true).map(Some),
            "values" => return finish_plot(source, header, false).map(Some),
            key => header.set(key, value.trim()).map_err(|message| source.error(message))?,
        }
    }
}

impl Header {
    /// Stores one `key: value` line.
    fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        let count = || {
            value.parse::<u64>().map_err(|_| format!("bad count `{}` for `{key}`", shorten(value)))
        };
        match key {
            "title" => value.clone_into(&mut self.title),
            "date" => self.date = Some(value.to_owned()),
            "plotname" => self.plot_name = Some(value.to_owned()),
            "command" => self.commands.push(value.to_owned()),
            "option" => self.options.push(value.to_owned()),
            "no. variables" => self.variables = Some(count()?),
            "no. points" => self.points = Some(count()?),
            "dimensions" => {
                self.dimensions = dimensions(value)
                    .ok_or_else(|| format!("bad dimensions `{}`", shorten(value)))?;
            }
            "flags" => {
                for flag in value.split_whitespace() {
                    match flag.to_ascii_lowercase().as_str() {
                        "real" => self.complex = false,
                        "complex" => self.complex = true,
                        "padded" => self.unpadded = false,
                        "unpadded" => self.unpadded = true,
                        _ => return Err(format!("the flag `{}` is not supported", shorten(flag))),
                    }
                }
            }
            _ => return Err(format!("unknown header line `{}`", shorten(key))),
        }
        Ok(())
    }
}

/// Reads `3,10` or `[3][10]`.
fn dimensions(text: &str) -> Option<Vec<u64>> {
    text.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .replace("][", ",")
        .split(',')
        .map(|part| part.trim().parse().ok())
        .collect()
}

/// Reads one line per variable: number, name, type and plot hints. The first
/// may stand on the `Variables:` line itself.
fn read_variables<R: BufRead>(
    source: &mut Source<R>,
    header: &mut Header,
    first: &str,
) -> Result<(), RawError> {
    let Some(count) = header.variables else {
        return Err(source.error("the number of variables is missing"));
    };
    if !header.columns.is_empty() {
        return Err(source.error("a plot has two lists of variables"));
    }
    let mut pending = Some(first.to_owned()).filter(|line| !line.trim().is_empty());
    for index in 0..count {
        let line = match pending.take() {
            Some(line) => line,
            None => source.line()?.ok_or_else(|| {
                source.error(format!("only {index} of {count} variables are listed"))
            })?,
        };
        let mut words = line.split_whitespace();
        let (Some(number), Some(name), Some(kind)) = (words.next(), words.next(), words.next())
        else {
            return Err(source.error(format!("bad variable line `{}`", shorten(&line))));
        };
        if number.parse() != Ok(index) {
            return Err(source.error(format!("variable {index} is numbered `{}`", shorten(number))));
        }
        let quantity = quantity(kind);
        let raw = RawVariable {
            type_name: kind.to_owned(),
            attributes: words.map(str::to_owned).collect(),
        };
        header.columns.push((Variable { name: full_name(name, quantity), quantity }, raw));
    }
    Ok(())
}

/// Old files name a numeric node by its number alone.
fn full_name(name: &str, quantity: Quantity) -> String {
    match quantity {
        Quantity::Voltage if name.starts_with(|c: char| c.is_ascii_digit()) => format!("v({name})"),
        Quantity::Current if name.starts_with(|c: char| c.is_ascii_digit()) => format!("i({name})"),
        _ => name.to_owned(),
    }
}

/// Checks the header, reads the values and puts the plot together.
fn finish_plot<R: BufRead>(
    source: &mut Source<R>,
    header: Header,
    binary: bool,
) -> Result<RawPlot, RawError> {
    let Some(plot_name) = header.plot_name else {
        return Err(source.error("the plot name is missing"));
    };
    let Some(points) = header.points else {
        return Err(source.error("the number of points is missing"));
    };
    if header.columns.is_empty() {
        return Err(source.error("a plot has no variables"));
    }
    let product = header.dimensions.iter().try_fold(1u64, |product, &n| product.checked_mul(n));
    if !header.dimensions.is_empty() && product != Some(points) {
        return Err(source.error(format!("the dimensions do not multiply to {points} points")));
    }
    let (variables, raw): (Vec<Variable>, Vec<RawVariable>) = header.columns.into_iter().unzip();
    let lengths =
        lengths(&raw, points, header.unpadded).map_err(|message| source.error(message))?;

    let mut columns = vec![Vec::new(); variables.len()];
    let read_values = if binary { read_binary } else { read_ascii };
    read_values(source, &mut columns, points, header.complex)?;
    let width = if header.complex { 2 } else { 1 };
    for (column, length) in columns.iter_mut().zip(lengths) {
        // The writer filled short vectors up with zeros that mean nothing.
        let used = usize::try_from(length).map_or(column.len(), |length| length * width);
        column.iter_mut().skip(used).for_each(|value| *value = f64::NAN);
    }
    let info = TableInfo {
        analysis: analysis_name(&plot_name),
        title: header.title,
        complex: header.complex,
        variables,
    };
    Ok(RawPlot {
        plot_name,
        date: header.date,
        commands: header.commands,
        options: header.options,
        dimensions: header.dimensions,
        variables: raw,
        table: Table { info, columns, complete: true, openings: Openings::default() },
    })
}

/// How many points of each column are real data. A `dims=` hint marks a column
/// that is shorter than the plot.
fn lengths(variables: &[RawVariable], points: u64, unpadded: bool) -> Result<Vec<u64>, String> {
    let length = |variable: &RawVariable| {
        let Some(hint) = variable.attributes.iter().find_map(|hint| hint.strip_prefix("dims="))
        else {
            return Ok(points);
        };
        let length = dimensions(hint)
            .and_then(|sizes| sizes.iter().try_fold(1u64, |product, &n| product.checked_mul(n)))
            .filter(|&length| length <= points)
            .ok_or_else(|| format!("bad dimensions `{}`", shorten(hint)))?;
        if length < points && unpadded {
            return Err("unpadded vectors of different lengths are not supported".to_owned());
        }
        Ok(length)
    };
    variables.iter().map(length).collect()
}

fn read_binary<R: BufRead>(
    source: &mut Source<R>,
    columns: &mut [Vec<f64>],
    points: u64,
    complex: bool,
) -> Result<(), RawError> {
    let cell = if complex { 16 } else { 8 };
    let mut row = vec![0; columns.len() * cell];
    for point in 0..points {
        source.bytes(&mut row, point)?;
        for (column, bytes) in columns.iter_mut().zip(row.chunks_exact(cell)) {
            let numbers = bytes.as_chunks::<8>().0;
            column.extend(numbers.iter().map(|&bytes| f64::from_le_bytes(bytes)));
        }
    }
    Ok(())
}

fn read_ascii<R: BufRead>(
    source: &mut Source<R>,
    columns: &mut [Vec<f64>],
    points: u64,
    complex: bool,
) -> Result<(), RawError> {
    for point in 0..points {
        let index = source.token()?;
        if index.is_empty() {
            return Err(source.error(format!("the file ends after {point} of {points} points")));
        }
        if index.parse() != Ok(point) {
            return Err(source.error(format!("point {point} is numbered `{}`", shorten(&index))));
        }
        for column in &mut *columns {
            for _ in 0..if complex { 2 } else { 1 } {
                let token = source.token()?;
                let value = token.parse().map_err(|_| {
                    source.error(format!("`{}` in point {point} is not a number", shorten(&token)))
                })?;
                column.push(value);
            }
        }
    }
    Ok(())
}

/// Keeps error messages short and printable.
fn shorten(text: &str) -> String {
    text.chars().take(40).flat_map(char::escape_debug).collect()
}
