//! Commands about the digital nodes of an analysis: `edisplay`, `eprint`,
//! `eprvcd` and `esave`.

use std::fmt::Write as _;

use ohmic_base::vcd::{self, Tick};
use ohmic_results::Quantity;

use super::{Done, Interpreter};
use crate::date;
use crate::lexer::words;
use crate::number::{general, scientific};
use crate::plot::Plot;
use crate::value::Vector;

impl Interpreter<'_> {
    pub(super) fn event_command(&mut self, keyword: &str, text: &str) -> Option<Done> {
        let names = words(&text.to_ascii_lowercase());
        let result = match keyword {
            "edisplay" => Ok(self.list_events()),
            "eprint" => self.chosen(&names, false).map(|(times, nodes)| table(&times, &nodes)),
            "eprvcd" => self.dump(&names),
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

    /// The analysis whose digital nodes count: that of the current plot, or the one from which
    /// `linearize`, `fft` and the like have made it. For any other plot it is the last one.
    fn event_plot(&self) -> &Plot {
        let has_events = |plot: &&Plot| plot.simulated && plot.vectors.iter().any(is_event);
        let current = self.plots.current();
        if let Some(source) = current.source {
            return self.plots.get(source).unwrap_or(current);
        }
        let last = || self.plots.newest_first().map(|(_, plot)| plot).find(has_events);
        Some(current).filter(has_events).or_else(last).unwrap_or(current)
    }

    fn list_events(&self) -> String {
        let plot = self.event_plot();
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

    /// `eprvcd [-a] [-t timescale] node ...`. Analog nodes have a value at every change of a
    /// digital one, or with `-a` at every time.
    fn dump(&self, words: &[String]) -> Result<String, String> {
        let mut layout = Layout { tick: None, has_all: false };
        let mut words = words;
        loop {
            words = match words {
                [option, rest @ ..] if option == "-a" => {
                    layout.has_all = true;
                    rest
                }
                [option, value, rest @ ..] if option == "-t" => {
                    let tick = read_tick(value);
                    let message = || format!("`{value}` is no time scale such as `1p` or `100n`");
                    layout.tick = Some(tick.ok_or_else(message)?);
                    rest
                }
                [option, ..] if option.starts_with('-') => {
                    return Err(format!("`eprvcd` has no option `{option}`, only `-a` and `-t`"));
                }
                _ => break,
            }
        }
        let (times, nodes) = self.chosen(words, true)?;
        let open = &self.event_plot().open;
        let open = nodes.iter().map(|node| open.get(&node.name).cloned().unwrap_or_default());
        Ok(dump(&times, &nodes, &open.collect::<Vec<_>>(), &layout))
    }

    /// The scale and the named vectors. Analog ones are possible too if
    /// `any_kind`.
    fn chosen(&self, names: &[String], any_kind: bool) -> Result<(Vec<f64>, Vec<Vector>), String> {
        let plot = self.event_plot();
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
    let named = |name: &str| plot.position(name).map(|at| &plot.vectors[at]);
    let mut found = named(name);
    if !any_kind && found.is_some_and(|vector| !is_event(vector)) {
        // The digital side of an analog node has a name of its own.
        let sides = ["atod", "dtoa", "bidi"].map(|side| named(&format!("{name}${side}")));
        found = sides.into_iter().flatten().next().or(found);
    }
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

/// How `eprvcd` writes its file.
struct Layout {
    tick: Option<Tick>,
    /// Whether analog nodes have a value for every row.
    has_all: bool,
}

/// Reads `1p`, `10ns` or `100us`.
fn read_tick(text: &str) -> Option<Tick> {
    let text = text.strip_suffix('s').unwrap_or(text);
    Tick::parse(&format!("{text}s"))
}

/// Rows with the states of digital nodes and the numbers of the others, at each change.
fn moments(
    times: &[f64],
    nodes: &[Vector],
    open: &[Vec<f64>],
    has_all: bool,
) -> Vec<(f64, Vec<Value>)> {
    let columns: Vec<Vec<f64>> = nodes.iter().map(|node| node.data.reals()).collect();
    // The rows count with their last value at each time, and the times at which a node opens with
    // the row before.
    let mut points: Vec<(f64, usize)> = Vec::new();
    for (row, &time) in times.iter().enumerate() {
        points.pop_if(|(last, _)| *last == time);
        points.push((time, row));
    }
    for &time in open.iter().flatten() {
        let row = times.partition_point(|known| *known <= time);
        if row > 0 && times[row - 1] != time {
            points.push((time, row - 1));
        }
    }
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    let value = |(time, row): (f64, usize), node: usize| {
        if !is_digital(&nodes[node]) {
            Value::Number(columns[node][row])
        } else if open[node].partition_point(|at| *at <= time) % 2 == 1 {
            Value::State('z')
        } else {
            Value::State(letter(columns[node][row], 'x'))
        }
    };
    let mut found: Vec<(f64, Vec<Value>)> = Vec::new();
    for point in points {
        let values: Vec<Value> = (0..nodes.len()).map(|node| value(point, node)).collect();
        let is_new = found.last().is_none_or(|(_, last)| {
            let mut changed = nodes.iter().zip(values.iter().zip(last));
            changed.any(|(node, (new, old))| new != old && (has_all || is_event(node)))
        });
        if is_new {
            found.push((point.0, values));
        }
    }
    found
}

/// What a file shows of a node.
#[derive(Clone, Copy, PartialEq)]
enum Value {
    State(char),
    Number(f64),
}

/// A value change dump, which programs such as `GTKWave` show.
fn dump(times: &[f64], nodes: &[Vector], open: &[Vec<f64>], layout: &Layout) -> String {
    let stop = times.last().copied().unwrap_or(0.0);
    let tick = layout.tick.unwrap_or_else(|| Tick::reaching(stop));
    let mut text = format!(
        "$date {} $end\n$version ohmic {} $end\n$timescale {tick} $end\n",
        date::now(),
        env!("CARGO_PKG_VERSION")
    );
    let codes: Vec<String> = (0..nodes.len()).map(vcd::code).collect();
    for (node, code) in nodes.iter().zip(&codes) {
        let kind = if is_digital(node) { "wire" } else { "real" };
        let _ = writeln!(text, "$var {kind} 1 {code} {} $end", node.name);
    }
    text.push_str("$enddefinitions $end\n");
    let mut last: Option<Vec<Value>> = None;
    let mut end = 0;
    for (time, values) in moments(times, nodes, open, layout.has_all) {
        match last {
            None => text.push_str("$dumpvars\n"),
            Some(_) => {
                let _ = writeln!(text, "#{}", tick.count(time));
            }
        }
        for (at, (value, code)) in values.iter().zip(&codes).enumerate() {
            if last.as_ref().is_some_and(|last| last[at] == *value) {
                continue;
            }
            match value {
                Value::State(state) => vcd::push_bit(&mut text, *state, code),
                Value::Number(value) => {
                    let _ = writeln!(text, "r{} {code}", general(*value, 16));
                }
            }
        }
        if last.is_none() {
            text.push_str("$end\n");
        }
        last = Some(values);
        end = tick.count(time);
    }
    if tick.count(stop) > end {
        let _ = writeln!(text, "#{}", tick.count(stop));
    }
    text
}
