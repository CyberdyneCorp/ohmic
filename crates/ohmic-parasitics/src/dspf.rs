//! Reads DSPF, the Detailed Standard Parasitic Format: a netlist of SPICE with resistors
//! and capacitors, whose comments with `*|` say which net and pin each node belongs to.
//!
//! The comments have parentheses or not, as different programs write them:
//!
//! ```text
//! *|NET name capacitance
//! *|P (port type capacitance x y)
//! *|I (instance:pin instance pin type capacitance x y)
//! *|S (net:number x y)
//! ```

use std::ops::Range;

use ohmic_base::{Diagnostic, SourceId, parse_number};

use crate::network::{Branch, Network, NodeId, PinKind};
use crate::text::{Reader, plain};
use crate::{MALFORMED, UNSUPPORTED};

/// Remarks of the header that change nothing.
const REMARKS: [&str; 10] = [
    "dspf",
    "rspf",
    "design",
    "date",
    "vendor",
    "program",
    "version",
    "busbit",
    "bus_delimiter",
    "global_temperature",
];

/// A word of a line, and where it is.
type Word<'a> = (&'a str, Range<usize>);

struct Dspf {
    reader: Reader,
    /// The net whose parts are being read.
    net: Option<usize>,
    /// The capacitance that the file gives for each net.
    totals: Vec<f64>,
}

pub(crate) fn read(text: &str, source: SourceId) -> (Network, Vec<Diagnostic>) {
    let mut dspf = Dspf { reader: Reader::new(text, source), net: None, totals: Vec::new() };
    let mut statement: Vec<Word<'_>> = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let indent = line.len() - line.trim_start().len();
        let body = line.trim();
        if dspf.reader.stopped {
            break;
        }
        let is_continued = body.starts_with('+') || body.starts_with("*|+");
        if is_continued {
            let sign = body.find('+').unwrap_or_default() + 1;
            statement.extend(words(&body[sign..], start + indent + sign));
            continue;
        }
        if body.is_empty() {
            continue;
        }
        if body.starts_with('*') && !body.starts_with("*|") {
            // Behind this title come the elements of the circuit, resistors among them.
            if body.to_ascii_lowercase().contains("instance section") {
                dspf.statement(&std::mem::take(&mut statement));
                dspf.net = None;
            }
            continue;
        }
        dspf.statement(&std::mem::take(&mut statement));
        statement.extend(words(body, start + indent));
    }
    dspf.statement(&statement);
    dspf.reader.network.assign_the_rest();
    dspf.add_totals();
    (dspf.reader.network, dspf.reader.messages)
}

/// The words of a line up to a `$`, where the place of a part follows.
fn words(line: &str, start: usize) -> impl Iterator<Item = Word<'_>> {
    let is_space = |c: char| c.is_whitespace() || matches!(c, '(' | ')' | ',');
    let mut at = 0;
    let next = move || {
        at += line[at..].len() - line[at..].trim_start_matches(is_space).len();
        let rest = &line[at..];
        let word = &rest[..rest.find(is_space).unwrap_or(rest.len())];
        let from = start + at;
        at += word.len();
        (!word.is_empty()).then_some((word, from..from + word.len()))
    };
    std::iter::from_fn(next).take_while(|(word, _)| !word.starts_with('$') && *word != ";")
}

impl Dspf {
    fn statement(&mut self, words: &[Word<'_>]) {
        let Some(((first, at), rest)) = words.split_first() else { return };
        if let Some(keyword) = first.strip_prefix("*|") {
            // Some programs leave a space behind the mark.
            return match rest.split_first() {
                Some(((keyword, at), rest)) if first.len() == 2 => self.comment(keyword, at, rest),
                _ => self.comment(keyword, at, rest),
            };
        }
        match first.chars().next().map(|letter| letter.to_ascii_lowercase()) {
            Some('r' | 'c') if self.net.is_some() => self.part(first, at, rest),
            Some('l' | 'k') if self.net.is_some() => {
                let message = "inductors of nets are not supported";
                self.reader.error(UNSUPPORTED, message, at.clone());
            }
            // The elements of the circuit are in the netlist.
            Some('x' | 'm' | 'q' | 'd' | 'j') => self.net = None,
            // Statements around the nets, such as `.subckt`, or resistors of the circuit.
            _ => {}
        }
    }

    fn comment(&mut self, keyword: &str, at: &Range<usize>, rest: &[Word<'_>]) {
        let keyword = keyword.to_ascii_lowercase();
        match (keyword.as_str(), rest) {
            ("divider" | "delimiter", [(sign, place), ..]) => {
                let mut signs = sign.trim_matches('"').chars();
                match (signs.next(), signs.next()) {
                    (Some(sign), None) if keyword == "divider" => {
                        self.reader.network.divider = sign
                    }
                    (Some(sign), None) => self.reader.network.delimiter = sign,
                    _ => {
                        let message = format!("`*|{keyword}` needs one character");
                        self.reader.error(MALFORMED, message, place.clone());
                    }
                }
            }
            ("ground_net", [_, ..]) => {
                for (name, place) in rest {
                    let node = self.reader.node(name, place.clone());
                    self.reader.network.grounds.push(node);
                }
            }
            ("net", [(name, place), ..]) => {
                let node = self.reader.node(name, place.clone());
                self.net = Some(self.reader.net(node, place.clone()));
                let total = rest.get(1).map_or(Some(0.0), |(text, _)| parse_number(text));
                if total.is_none() {
                    let message = "this capacitance of a net is no number, and has no effect";
                    self.reader.warn(message, rest[1].1.clone());
                }
                self.totals.push(total.unwrap_or_default());
            }
            ("p", [(name, place), ..]) => {
                if let Some(net) = self.current(at) {
                    let node = self.reader.node(name, place.clone());
                    let direction = rest.get(1).map_or("", |(text, _)| text);
                    self.reader.pin(net, (node, PinKind::Port), direction, place.clone());
                }
            }
            ("i", [(name, place), (instance, _), (pin, _), ..]) => {
                if let Some(net) = self.current(at) {
                    let node = self.reader.node(name, place.clone());
                    let direction = rest.get(3).map_or("", |(text, _)| text);
                    self.take_names(&[instance, pin], place);
                    let text = |name| plain(name).into_owned().into_boxed_str();
                    let kind = PinKind::Of { instance: text(instance), pin: text(pin) };
                    self.reader.pin(net, (node, kind), direction, place.clone());
                }
            }
            ("s", [(name, place), ..]) => {
                if let Some(net) = self.current(at) {
                    let node = self.reader.node(name, place.clone());
                    self.reader.belongs(node, net, place.clone());
                }
            }
            ("divider" | "delimiter" | "ground_net" | "net" | "p" | "i" | "s", _) => {
                let message = format!("`*|{}` is not complete", keyword.to_ascii_uppercase());
                self.reader.error(MALFORMED, message, at.clone());
            }
            (known, _) if REMARKS.contains(&known) => {}
            _ => {
                let message = format!("`*|{keyword}` is not known and left out");
                self.reader.warn(message, at.clone());
            }
        }
    }

    /// A net without any capacitor may say no more than its total capacitance.
    fn add_totals(&mut self) {
        let network = &mut self.reader.network;
        let mut has_capacitor = vec![false; network.nets.len()];
        for end in network.capacitors.iter().flat_map(|branch| branch.ends) {
            if let Some(net) = network.net_of(end) {
                has_capacitor[net] = true;
            }
        }
        for (net, value) in self.totals.iter().copied().enumerate() {
            if !has_capacitor[net] && value != 0.0 {
                let ends = [network.nets[net].node, NodeId::GROUND];
                network.capacitors.push(Branch { ends, value });
            }
        }
    }

    /// Counts names that are kept beside those of the nodes.
    fn take_names(&mut self, names: &[&str], at: &Range<usize>) {
        self.reader.take_room(names.iter().map(|name| name.len()).sum(), at.clone());
    }

    /// The net that a pin belongs to.
    fn current(&mut self, at: &Range<usize>) -> Option<usize> {
        if self.net.is_none() {
            let message = "this pin or node stands before the first `*|NET`";
            self.reader.error(MALFORMED, message, at.clone());
        }
        self.net
    }

    /// `r1 a b 5` or `c1 a b 1f`.
    fn part(&mut self, name: &str, at: &Range<usize>, rest: &[Word<'_>]) {
        let (Some(net), [(first, a), (second, b), (value, place), more @ ..]) = (self.net, rest)
        else {
            let message = format!("`{name}` needs two nodes and a value");
            return self.reader.error(MALFORMED, message, at.clone());
        };
        let own = value.split_once('=').filter(|(key, _)| {
            name.len() >= key.len() && {
                let key = key.to_ascii_lowercase();
                matches!(key.as_str(), "r" | "c") && name.to_ascii_lowercase().starts_with(&key)
            }
        });
        let Some(value) = parse_number(own.map_or(value, |(_, value)| value)) else {
            let message = format!("`{value}` is not a number");
            return self.reader.error(MALFORMED, message, place.clone());
        };
        if let Some((extra, place)) = more.first() {
            let message = format!("`{extra}` and what follows on this line have no effect");
            self.reader.warn(message, place.clone());
        }
        let ends = [self.reader.node(first, a.clone()), self.reader.node(second, b.clone())];
        let at = at.start..place.end;
        if name.starts_with(['r', 'R']) {
            return self.reader.resistor(net, ends, value, at);
        }
        self.reader.network.capacitors.push(Branch { ends, value });
    }
}
