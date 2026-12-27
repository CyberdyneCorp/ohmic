//! Commands about the digital nodes of the current plot: `edisplay`, `eprint`,
//! `eprvcd` and `esave`.

use std::fmt::Write as _;

use ohmic_results::Quantity;

use super::{Done, Interpreter};
use crate::date;
use crate::lexer::words;
use crate::number::{general, scientific};
use crate::plot::Plot;
use crate::value::Vector;

/// Ticks per second in a file for waveform viewers.
const TICKS: f64 = 1e15;

impl Interpreter<'_> {
    pub(super) fn event_command(&mut self, keyword: &str, text: &str) -> Option<Done> {
        let names = words(&text.to_ascii_lowercase());
        let result = match keyword {
            "edisplay" => Ok(self.list_events()),
            "eprint" => self.chosen(&names, false).map(|(times, nodes)| table(&times, &nodes)),
            "eprvcd" => self.chosen(&names, true).map(|(times, nodes)| dump(&times, &nodes)),
            "esave" => {
                if names != ["all"] {
                    self.warn("`esave` has no effect: digital nodes are always kept");
                }
                return Some(Ok(()));
            }
            _ => return None,
        };
        Some(result.map(|text| self.print(&text)))
    }

    fn list_events(&self) -> String {
        let plot = self.plots.current();
        let mut list = format!("List of event nodes in plot {}\n", plot.id);
        list += "    node name           : type , number of events\n\n";
        for node in plot.vectors.iter().filter(|vector| is_event(vector)) {
            let values = node.data.reals();
            let events = 1 + values.windows(2).filter(|pair| pair[0] != pair[1]).count();
            let kind = if is_digital(node) { "d" } else { "real" };
            let _ = writeln!(list, "    {:<20}: {kind:<5},{events:>6}", node.name);
        }
        list
    }

    /// The scale and the named vectors. Analog ones are possible too if
    /// `any_kind`.
    fn chosen(&self, names: &[String], any_kind: bool) -> Result<(Vec<f64>, Vec<Vector>), String> {
        let plot = self.plots.current();
        let scale = plot.scale().ok_or("the plot has no scale")?.data.reals();
        if names.is_empty() {
            return Err("name at least one node".to_owned());
        }
        let node = |name: &String| node(plot, name, any_kind, scale.len());
        let nodes = names.iter().map(node).collect::<Result<_, _>>()?;
        Ok((scale, nodes))
    }
}

/// Whether it belongs to the digital part, with a level or a number.
fn is_event(vector: &Vector) -> bool {
    is_digital(vector) || vector.quantity == Quantity::Number
}

fn is_digital(vector: &Vector) -> bool {
    vector.quantity == Quantity::Logic
}

fn node(plot: &Plot, name: &str, any_kind: bool, rows: usize) -> Result<Vector, String> {
    let found = plot.position(name).map(|at| &plot.vectors[at]);
    let vector = found.ok_or_else(|| format!("there is no node `{name}`"))?;
    if !(any_kind || is_event(vector)) {
        return Err(format!("`{name}` is not a digital node"));
    }
    if vector.len() != rows || vector.data.is_complex() {
        return Err(format!("`{name}` has no value for every time"));
    }
    Ok(vector.clone())
}

/// Rows in which a node differs from the last one listed. Of several rows at
/// the same time only the last one counts.
fn changes(times: &[f64], nodes: &[Vector]) -> Vec<(f64, Vec<f64>)> {
    let columns: Vec<Vec<f64>> = nodes.iter().map(|node| node.data.reals()).collect();
    let mut found: Vec<(f64, Vec<f64>)> = Vec::new();
    for (row, &time) in times.iter().enumerate() {
        if times.get(row + 1) == Some(&time) {
            continue;
        }
        let values: Vec<f64> = columns.iter().map(|column| column[row]).collect();
        if found.last().is_none_or(|(_, last)| *last != values) {
            found.push((time, values));
        }
    }
    found
}

/// The levels after every change.
fn table(times: &[f64], nodes: &[Vector]) -> String {
    let mut text = "\n**** Results Data ****\n\nTime or Step\n".to_owned();
    for node in nodes {
        let _ = writeln!(text, "{}", node.name);
    }
    text.push_str("\n\n");
    for (time, values) in changes(times, nodes) {
        text += &scientific(time, 9);
        for (node, value) in nodes.iter().zip(values) {
            let _ = if is_digital(node) {
                write!(text, "    {}", letter(value, 'U'))
            } else {
                write!(text, "    {}", scientific(value, 6))
            };
        }
        text.push('\n');
    }
    text.push('\n');
    text
}

const fn letter(level: f64, unknown: char) -> char {
    if level == 0.0 {
        '0'
    } else if level == 1.0 {
        '1'
    } else {
        unknown
    }
}

/// A value change dump, which programs such as `GTKWave` show.
fn dump(times: &[f64], nodes: &[Vector]) -> String {
    let mut text = format!(
        "$date {} $end\n$version ohmic {} $end\n$timescale 1 fs $end\n",
        date::now(),
        env!("CARGO_PKG_VERSION")
    );
    let codes: Vec<String> = (0..nodes.len()).map(code).collect();
    for (node, code) in nodes.iter().zip(&codes) {
        let kind = if is_digital(node) { "wire" } else { "real" };
        let _ = writeln!(text, "$var {kind} 1 {code} {} $end", node.name);
    }
    text.push_str("$enddefinitions $end\n");
    let mut last: Option<Vec<f64>> = None;
    for (time, values) in changes(times, nodes) {
        match last {
            None => text.push_str("$dumpvars\n"),
            Some(_) => {
                let _ = writeln!(text, "#{:.0}", time * TICKS);
            }
        }
        for (at, (node, code)) in nodes.iter().zip(&codes).enumerate() {
            if last.as_ref().is_some_and(|last| last[at] == values[at]) {
                continue;
            }
            let _ = if is_digital(node) {
                writeln!(text, "{}{code}", letter(values[at], 'x'))
            } else {
                writeln!(text, "r{} {code}", general(values[at], 16))
            };
        }
        if last.is_none() {
            text.push_str("$end\n");
        }
        last = Some(values);
    }
    text
}

/// A short name out of the printable characters.
fn code(mut index: usize) -> String {
    const FIRST: u8 = b'!';
    const COUNT: usize = 94;
    let mut code = String::new();
    loop {
        code.push(char::from(FIRST + (index % COUNT) as u8));
        index /= COUNT;
        if index == 0 {
            return code;
        }
        index -= 1;
    }
}
