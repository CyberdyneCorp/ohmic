//! Currents into elements and subcircuits that have no unknown of their own for them.
//!
//! As ngspice does for `.probe`, a source of 0 V goes between the terminal and its node. Its
//! current is then an unknown like any other, which every analysis has. The node that this adds
//! has the voltage of the other one, so no result shows it.

use std::collections::{HashMap, HashSet};

use ohmic_base::{Diagnostic, Span, Unknown};
use ohmic_device::{ElementKind, ElementSpec, Layout, PROBE, ParamSet, SourceSpec};
use ohmic_event::Connection;
use ohmic_syntax::{Combine, Expr};

use crate::code;
use crate::derived::Derived;
use crate::detach::Port;
use crate::elaborate::{Elaborator, ElementInfo};
use crate::link::Link;
use crate::request::Save;
use crate::request::device_name;
use crate::scope::ScopeId;

/// A device that `.probe` names.
struct Probed {
    name: String,
    is_instance: bool,
    /// The name and the node of each terminal, in the order of the netlist.
    terminals: Vec<(String, Unknown)>,
}

/// A current to measure.
struct Meter {
    /// The name of the current in the results, as in `i(name)`.
    name: String,
    device: String,
    terminal: usize,
    is_instance: bool,
    node: Unknown,
    span: Span,
}

/// The currents that somebody asks for.
#[derive(Default)]
pub(crate) struct Meters {
    list: Vec<Meter>,
    branches: HashMap<String, Unknown>,
    /// Where the elements are, by name.
    places: HashMap<String, Place>,
}

#[derive(Clone, Copy)]
enum Place {
    Draft(usize),
    Line(usize),
}

/// What `.probe` adds to the results.
#[derive(Default)]
pub(crate) struct Shown(Vec<String>);

/// The names of the terminals of an element, those of ngspice.
fn terminal_name(letter: char, index: usize) -> String {
    let names: &[&str] = match letter {
        'd' => &["a", "c"],
        'q' => &["c", "b", "e", "s"],
        'j' | 'z' => &["d", "g", "s"],
        'm' => &["d", "g", "s", "b_tj"],
        _ => &[],
    };
    names.get(index).map_or_else(|| format!("n{}", index + 1), |name| (*name).to_owned())
}

/// Splits `i(m1,g) vd(m1:1, m2:3) alli` into words and calls with their arguments.
fn items(text: &str) -> Vec<(String, Vec<String>)> {
    let mut found = Vec::new();
    let mut rest = text.trim_start_matches(is_separator);
    while !rest.is_empty() {
        let end = rest.find(|c| is_separator(c) || c == '(').unwrap_or(rest.len());
        let (name, after) = rest.split_at(end);
        let call = after.trim_start().strip_prefix('(').and_then(|inside| inside.split_once(')'));
        let (arguments, after) = match call {
            Some((inside, after)) => (inside, after),
            None => ("", after.trim_start_matches('(')),
        };
        let arguments = arguments.split(is_separator).filter(|word| !word.is_empty());
        found.push((name.to_owned(), arguments.map(str::to_owned).collect()));
        rest = after.trim_start_matches(is_separator);
    }
    found
}

fn is_separator(letter: char) -> bool {
    letter.is_whitespace() || letter == ','
}

impl Elaborator {
    /// The unknown with the current of an element, for an expression or a result. A source
    /// measures the current of one with two terminals that has no such unknown.
    pub(crate) fn measured(
        &mut self,
        scope: ScopeId,
        name: &str,
        span: Span,
    ) -> Result<(Unknown, ElementInfo), Diagnostic> {
        let full = format!("{}{}", self.scopes[scope].path, device_name(name));
        if let Some(info) = self.elements.get(&full).copied() {
            if let Some(&branch) = self.meters.branches.get(&full) {
                return Ok((branch, info));
            }
            if info.branch.is_none() && info.terminals == 2 {
                let meter = Meter {
                    name: full.clone(),
                    device: full,
                    terminal: 0,
                    is_instance: false,
                    node: Unknown::GROUND,
                    span,
                };
                return Ok((self.measure(meter), info));
            }
        } else if let Some(&branch) = self.meters.branches.get(&full) {
            // A terminal, such as `m1:g`.
            return Ok((branch, ElementInfo::hidden(span)));
        }
        self.branch(scope, name, span)
    }

    fn measure(&mut self, meter: Meter) -> Unknown {
        if let Some(&branch) = self.meters.branches.get(&meter.name) {
            return branch;
        }
        let branch = self.layout.branch(&format!("{}{PROBE}", meter.name));
        self.layout.rename(branch, &meter.name);
        self.meters.branches.insert(meter.name.clone(), branch);
        self.meters.list.push(meter);
        branch
    }

    /// Asks for the currents in the text of a measurement, such as `i(r1)`.
    pub(crate) fn measure_names(&mut self, text: &str, span: Span) {
        let text = text.to_ascii_lowercase();
        for (at, _) in text.match_indices("i(") {
            let is_word = |letter: char| letter.is_alphanumeric() || letter == '_';
            if !text[..at].ends_with(is_word)
                && let Some((name, _)) = text[at + 2..].split_once(')')
            {
                // A name that does not exist is reported with the results.
                let _ = self.measured(ScopeId::MAIN, name.trim(), span);
            }
        }
    }

    /// `.probe alli i(r1) i(m1,g) vd(m1:d:s) p(q1)`.
    pub(crate) fn probe_results(&mut self, text: &str, span: Span) {
        self.find_places();
        for (name, arguments) in items(&text.to_ascii_lowercase()) {
            let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
            let done = match (name.as_str(), &words[..]) {
                ("alli", []) => {
                    self.probe_all(span);
                    Ok(())
                }
                ("i", [device]) => self.probe_currents(device, None, span),
                ("i", [device, terminal]) => self.probe_currents(device, Some(terminal), span),
                ("vd", [device]) => self.probe_voltage(device, span),
                ("vd", [first, second]) => self.probe_distance(first, second, span),
                ("p", [device]) => self.probe_power(device, span),
                ("v", [node]) => match self.locate(ScopeId::MAIN, node) {
                    Ok(_) => {
                        self.shown.0.push(format!("v({node})"));
                        Ok(())
                    }
                    Err(_) => Err(format!("there is no node `{node}`")),
                },
                _ => {
                    let written = if words.is_empty() {
                        name.clone()
                    } else {
                        format!("{name}({})", words.join(","))
                    };
                    Err(format!(
                        "`.probe` knows `alli`, `i(...)`, `vd(...)`, `p(...)` and `v(...)`, \
                         but not `{written}`"
                    ))
                }
            };
            if let Err(message) = done {
                self.leave_out(&message, span);
            }
        }
    }

    fn find_places(&mut self) {
        if self.meters.places.is_empty() {
            let drafts = self.drafts.iter().enumerate();
            let drafts = drafts.map(|(at, draft)| (draft.spec.name.clone(), Place::Draft(at)));
            let lines = self.lines.iter().enumerate();
            let lines = lines.map(|(at, line)| (line.name.clone(), Place::Line(at)));
            self.meters.places = drafts.chain(lines).collect();
        }
    }

    fn leave_out(&mut self, message: &str, span: Span) {
        let message = format!("{message}, so this is left out");
        self.missing(Diagnostic::warning(code::UNKNOWN_OUTPUT, message, span));
    }

    /// The current into every terminal of the elements and instances of the main circuit.
    fn probe_all(&mut self, span: Span) {
        let names: Vec<String> =
            self.main.iter().map(|element| element.name.text.clone()).collect();
        let mut without = Vec::new();
        for name in names {
            if name.starts_with(['k', 'a']) || self.probe_currents(&name, None, span).is_err() {
                // A coupling has no terminal.
                without.extend((!name.starts_with('k')).then_some(name));
            }
        }
        if !without.is_empty() {
            let message = format!("the currents of `{}` cannot be measured", without.join("`, `"));
            self.leave_out(&message, span);
        }
    }

    /// The currents into a device, or into one of its terminals.
    fn probe_currents(
        &mut self,
        name: &str,
        terminal: Option<&str>,
        span: Span,
    ) -> Result<(), String> {
        let device = self.probed(name)?;
        let wanted = match terminal {
            Some(terminal) => vec![device.position(terminal)?],
            None if device.terminals.len() == 2 => {
                // One current says it all, and some elements have it already.
                if let Some(Some(_)) = self.elements.get(&device.name).map(|info| info.branch) {
                    self.shown.0.push(format!("i({})", device.name));
                    return Ok(());
                }
                self.check_contents(&device)?;
                self.meter(&device, 0, device.name.clone(), span);
                return Ok(());
            }
            None => (0..device.terminals.len()).collect(),
        };
        self.check_contents(&device)?;
        for index in wanted {
            let (terminal, _) = &device.terminals[index];
            self.meter(&device, index, format!("{}:{terminal}", device.name), span);
        }
        Ok(())
    }

    fn meter(&mut self, device: &Probed, terminal: usize, name: String, span: Span) {
        let shown = format!("i({name})");
        if !self.shown.0.contains(&shown) {
            self.shown.0.push(shown);
        }
        self.measure(Meter {
            name,
            device: device.name.clone(),
            terminal,
            is_instance: device.is_instance,
            node: device.terminals[terminal].1,
            span,
        });
    }

    /// `vd(r1)` or `vd(m1:d:s)`.
    fn probe_voltage(&mut self, text: &str, span: Span) -> Result<(), String> {
        let mut parts = text.split(':');
        let device = self.probed(parts.next().unwrap_or_default())?;
        let parts: Vec<&str> = parts.collect();
        let (ends, name) = match &parts[..] {
            [] if device.terminals.len() == 2 => {
                ([device.terminals[0].1, device.terminals[1].1], format!("vd_{}", device.name))
            }
            [first, second] => {
                let (first, a) = device.end(first)?;
                let (second, b) = device.end(second)?;
                ([a, b], format!("vd_{}:{first}:{second}", device.name))
            }
            _ => {
                return Err(format!(
                    "`vd({text})` needs two terminals, as in `vd({}:1:2)`",
                    device.name
                ));
            }
        };
        let value = self.difference(ends, span);
        self.show_value(name, &value, false, span)
    }

    /// `vd(m1:d, m2:s)`.
    fn probe_distance(&mut self, first: &str, second: &str, span: Span) -> Result<(), String> {
        let end = |text: &str| {
            let (name, terminal) = text
                .split_once(':')
                .ok_or_else(|| format!("`{text}` names no terminal, as `{text}:1` does"))?;
            let device = self.probed(name)?;
            let (terminal, node) = device.end(terminal)?;
            Ok::<_, String>((format!("{}:{terminal}", device.name), node))
        };
        let (first, a) = end(first)?;
        let (second, b) = end(second)?;
        let value = self.difference([a, b], span);
        self.show_value(format!("vd_{first}_{second}"), &value, false, span)
    }

    fn difference(&self, ends: [Unknown; 2], span: Span) -> Expr {
        let [a, b] = ends.map(|node| self.layout.name(node).to_owned());
        Expr::voltage(&a, &b, span)
    }

    /// The power that goes into a device: the sum of voltage and current over its terminals.
    fn probe_power(&mut self, name: &str, span: Span) -> Result<(), String> {
        let device = self.probed(name)?;
        self.check_contents(&device)?;
        let single = self.elements.get(&device.name).filter(|_| device.terminals.len() == 2);
        let single = single.copied();
        let mut sum: Option<Expr> = None;
        let mut add = |voltage: Expr, current: Expr| {
            let product = voltage.combine(Combine::Multiply, &current);
            sum = Some(match sum.take() {
                Some(sum) => sum.combine(Combine::Add, &product),
                None => product,
            });
        };
        if let Some(info) = single {
            // An expression has the current of one of the copies.
            let current = Expr::current(&device.name, span)
                .combine(Combine::Multiply, &Expr::number(info.copies, span));
            add(self.difference([device.terminals[0].1, device.terminals[1].1], span), current);
        } else {
            for (index, (terminal, node)) in device.terminals.iter().enumerate() {
                if node.is_ground() {
                    continue;
                }
                let meter = format!("{}:{terminal}", device.name);
                add(self.difference([*node, Unknown::GROUND], span), Expr::current(&meter, span));
                self.measure(Meter {
                    name: meter,
                    device: device.name.clone(),
                    terminal: index,
                    is_instance: device.is_instance,
                    node: *node,
                    span,
                });
            }
        }
        let zero = || Expr::number(0.0, span);
        self.show_value(format!("{}:power", device.name), &sum.unwrap_or_else(zero), true, span)
    }

    fn show_value(
        &mut self,
        name: String,
        value: &Expr,
        is_power: bool,
        span: Span,
    ) -> Result<(), String> {
        let value = self.derived_value(ScopeId::MAIN, value).map_err(|error| error.message)?;
        let Some(value) = value else { return Ok(()) };
        if !self.requests.derived.iter().any(|known| known.name == name) {
            self.requests.derived.push(Derived {
                name: name.clone(),
                value,
                is_power,
                is_of_option: false,
                span,
            });
        }
        self.shown.0.push(name);
        Ok(())
    }

    /// Finds a device by its full name.
    fn probed(&self, name: &str) -> Result<Probed, String> {
        let name = device_name(name);
        if let Some(ports) = self.main_ports.get(name) {
            let terminals = ports.clone();
            return Ok(Probed { name: name.to_owned(), is_instance: true, terminals });
        }
        let Some(info) = self.elements.get(name) else {
            let is_instance = self
                .elements
                .keys()
                .any(|known| known.strip_prefix(name).is_some_and(|rest| rest.starts_with('.')));
            return Err(if is_instance {
                format!("`{name}` is a subcircuit within another, whose currents are not measured")
            } else {
                format!("there is no element `{name}`")
            });
        };
        let nodes = self.terminals_of(name).filter(|nodes| !nodes.is_empty());
        let nodes = nodes.ok_or_else(|| format!("the currents of `{name}` cannot be measured"))?;
        let terminals = nodes.iter().enumerate();
        let terminals =
            terminals.map(|(at, node)| (terminal_name(info.letter, at), *node)).collect();
        Ok(Probed { name: name.to_owned(), is_instance: false, terminals })
    }

    fn terminals_of(&self, name: &str) -> Option<&[Unknown]> {
        Some(match *self.meters.places.get(name)? {
            Place::Draft(at) => &self.drafts[at].spec.terminals,
            Place::Line(at) => &self.lines[at].nodes,
        })
    }

    /// Fails for an instance some of whose current no source could measure.
    fn check_contents(&self, device: &Probed) -> Result<(), String> {
        if !device.is_instance {
            return Ok(());
        }
        let path = format!("{}.", device.name);
        let nodes: HashSet<Unknown> = device.terminals.iter().map(|(_, node)| *node).collect();
        let is_analog = |connection: &Connection| match connection {
            Connection::Digital { .. } | Connection::Real { .. } | Connection::Branch(_) => false,
            Connection::Voltage(ends)
            | Connection::Current(ends)
            | Connection::Conductance(ends)
            | Connection::Resistance(ends) => {
                ends.iter().any(|node| !node.is_ground() && nodes.contains(node))
            }
        };
        let of_code = self.code_drafts.iter().map(|draft| &draft.instance);
        let is_digital = of_code
            .filter(|instance| instance.name.starts_with(&path))
            .any(|instance| instance.ports.iter().flatten().any(is_analog))
            || self.primitives.is_inside(&path);
        if is_digital {
            return Err(format!(
                "`{}` has digital parts or code models at its nodes, whose currents are not \
                 measured",
                device.name
            ));
        }
        Ok(())
    }

    /// Puts the sources in, once every element and every request is known.
    pub(crate) fn insert_meters(&mut self) {
        let mut meters = std::mem::take(&mut self.meters.list);
        if meters.is_empty() {
            return;
        }
        self.find_places();
        // An element within a measured instance is behind its port.
        meters.sort_by_key(|meter| !meter.is_instance);
        // Several sources at one port are in series.
        let mut behind: HashMap<Port, Unknown> = HashMap::new();
        for meter in meters {
            let inner = self.layout.node(&format!("{}{PROBE}", meter.name));
            let outer = if meter.is_instance {
                let port = (meter.device, meter.terminal);
                self.move_port(&port, inner);
                behind.insert(port, inner).unwrap_or(meter.node)
            } else {
                let terminals = match self.meters.places.get(&meter.device) {
                    Some(&Place::Draft(at)) => &mut self.drafts[at].spec.terminals,
                    Some(&Place::Line(at)) => &mut self.lines[at].nodes,
                    // The element was found before.
                    None => continue,
                };
                let Some(end) = terminals.get_mut(meter.terminal) else { continue };
                std::mem::replace(end, inner)
            };
            self.layout.add_meter(inner, outer);
            let spec = ElementSpec {
                name: format!("{}{PROBE}", meter.name),
                kind: ElementKind::VoltageSource(Box::new(SourceSpec {
                    dc: Some(0.0),
                    ..SourceSpec::default()
                })),
                terminals: vec![outer, inner],
                model: None,
                params: ParamSet::default(),
            };
            self.named.clear();
            if self.add(ElementInfo::hidden(meter.span), spec, Link::None).is_none() {
                return;
            }
        }
    }

    /// Connects everything behind a port of an instance with `inner`.
    fn move_port(&mut self, port: &Port, inner: Unknown) {
        for draft in &mut self.drafts {
            let ends = draft.spec.terminals.iter_mut().zip(&draft.ports);
            ends.filter(|(_, behind)| behind.as_ref() == Some(port))
                .for_each(|(end, _)| *end = inner);
        }
        for (line, ports) in self.lines.iter_mut().zip(&self.line_ports) {
            let ends = line.nodes.iter_mut().zip(ports);
            ends.filter(|(_, behind)| behind.as_ref() == Some(port))
                .for_each(|(end, _)| *end = inner);
        }
    }

    /// Shows a result beside the choice of `.save`.
    pub(crate) fn show(&mut self, name: String) {
        self.shown.0.push(name);
    }

    /// Shows what `.probe` asks for beside the choice of `.save`. Without one all results are
    /// shown anyway.
    pub(crate) fn save_probes(&mut self) {
        let shown = std::mem::take(&mut self.shown.0);
        if self.requests.saves.iter().any(|save| save.analysis.is_none()) {
            let saves = shown.into_iter().map(|signal| Save { analysis: None, signal });
            self.requests.saves.extend(saves);
        }
    }
}

impl Probed {
    /// Which terminal a number from 1 on or a name means.
    fn position(&self, terminal: &str) -> Result<usize, String> {
        let number = terminal.parse::<usize>().ok().and_then(|number| number.checked_sub(1));
        let is_named = |(name, _): &(String, Unknown)| {
            // `b_tj` stands for the bulk or the temperature.
            name == terminal || name.split_once('_').is_some_and(|(name, _)| name == terminal)
        };
        // Ports of subcircuits may have numbers as names, and those count first.
        let named = self.terminals.iter().position(is_named);
        named.or(number).filter(|at| *at < self.terminals.len()).ok_or_else(|| {
            let names: Vec<&str> = self.terminals.iter().map(|(name, _)| name.as_str()).collect();
            format!("`{}` has no terminal `{terminal}`, but `{}`", self.name, names.join("`, `"))
        })
    }

    /// The name and the node of a terminal of `vd`, where 0 is ground.
    fn end(&self, terminal: &str) -> Result<(String, Unknown), String> {
        if terminal == "0" {
            return Ok(("0".to_owned(), Unknown::GROUND));
        }
        self.position(terminal).map(|at| self.terminals[at].clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_are_words_and_calls() {
        let call = |name: &str, arguments: &[&str]| {
            (name.to_owned(), arguments.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>())
        };
        assert_eq!(
            items(" alli, i(m1, g) vd (m1:1 , m2:3)p(x1)"),
            [
                call("alli", &[]),
                call("i", &["m1", "g"]),
                call("vd", &["m1:1", "m2:3"]),
                call("p", &["x1"]),
            ]
        );
        assert_eq!(items("i(r1"), [call("i", &[]), call("r1", &[])]);
        assert!(items(" , ").is_empty());
    }
}
