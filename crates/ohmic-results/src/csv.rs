//! Tables as comma-separated text.

use std::io::Write;

use ohmic_base::{SimError, SimResult};

use crate::{ResultSink, TableInfo};

/// Writes tables as comma-separated text while an analysis runs.
///
/// The first line names the columns. Numbers read back exactly. In a complex
/// table the scale is one real column and every other variable becomes two,
/// `re(name)` and `im(name)`. A blank line separates tables.
pub struct CsvWriter<W: Write> {
    out: W,
    table: Option<TableInfo>,
    line: String,
    started: bool,
}

impl<W: Write> CsvWriter<W> {
    /// Creates a writer. Give it a buffered output: it writes line by line.
    pub fn new(out: W) -> Self {
        Self { out, table: None, line: String::new(), started: false }
    }
}

impl<W: Write + Send> ResultSink for CsvWriter<W> {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        self.line.clear();
        if self.started {
            self.line.push('\n');
        }
        for (i, variable) in info.variables.iter().enumerate() {
            if i > 0 {
                self.line.push(',');
            }
            if info.complex && !(i == 0 && info.has_scale()) {
                self.line += &quote(&format!("re({})", variable.name));
                self.line.push(',');
                self.line += &quote(&format!("im({})", variable.name));
            } else {
                self.line += &quote(&variable.name);
            }
        }
        self.line.push('\n');
        self.out.write_all(self.line.as_bytes())?;
        self.started = true;
        self.table = Some(info.clone());
        Ok(())
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        let Some(info) = &self.table else {
            return Err(SimError::Request("a row arrived before its table".into()));
        };
        info.check_row(row)?;
        self.line.clear();
        for (i, value) in row.iter().enumerate() {
            // The imaginary part of the scale is always zero.
            if i == 1 && info.complex && info.has_scale() {
                continue;
            }
            if i > 0 {
                self.line.push(',');
            }
            // The debug form is the shortest text that reads back exactly and
            // switches to an exponent for very large and very small values.
            self.line += &format!("{value:?}");
        }
        self.line.push('\n');
        Ok(self.out.write_all(self.line.as_bytes())?)
    }

    fn end(&mut self) -> SimResult<()> {
        self.table = None;
        Ok(self.out.flush()?)
    }
}

/// Quotes a field that would otherwise be read as several.
fn quote(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Quantity, Variable};

    fn info(analysis: &'static str, complex: bool, names: &[&str]) -> TableInfo {
        let variables = names
            .iter()
            .map(|name| Variable { name: (*name).into(), quantity: Quantity::Other })
            .collect();
        TableInfo { analysis, title: "t".into(), complex, variables }
    }

    #[test]
    fn real_and_complex_tables() {
        let mut out = Vec::new();
        let mut csv = CsvWriter::new(&mut out);
        assert!(csv.row(&[1.0]).is_err());
        csv.begin(&info("tran", false, &["time", "v(a,b)"])).unwrap();
        csv.row(&[1e-12, 0.1]).unwrap();
        csv.row(&[2.0, f64::NAN]).unwrap();
        assert!(csv.row(&[2.0]).is_err());
        csv.end().unwrap();
        csv.begin(&info("ac", true, &["frequency", "v(out)"])).unwrap();
        csv.row(&[10.0, 0.0, 0.5, -0.25]).unwrap();
        csv.end().unwrap();
        let expected = "time,\"v(a,b)\"\n1e-12,0.1\n2.0,NaN\n\
                        \nfrequency,re(v(out)),im(v(out))\n10.0,0.5,-0.25\n";
        assert_eq!(String::from_utf8(out).unwrap(), expected);
    }

    #[test]
    fn quotes_are_doubled() {
        assert_eq!(quote("a\"b"), "\"a\"\"b\"");
    }
}
