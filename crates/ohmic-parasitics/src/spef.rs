//! Reads SPEF, the Standard Parasitic Exchange Format of IEEE 1481.
//!
//! Written from descriptions of the format that are public, with files of our own as
//! examples. A file is a sequence of words. Those that begin with `*` and a letter are
//! keywords, those with `*` and a digit stand for a name of the map.

use std::collections::HashMap;
use std::iter::Peekable;
use std::ops::Range;

use ohmic_base::{Diagnostic, SourceId};

use crate::network::{Branch, Network, NodeId, PinKind};
use crate::text::Reader;
use crate::{Corner, MALFORMED, UNSUPPORTED};

/// Statements outside of nets. Whatever is not known goes on until one of them.
const STATEMENTS: [&str; 26] = [
    "*spef",
    "*design",
    "*date",
    "*vendor",
    "*program",
    "*version",
    "*design_flow",
    "*divider",
    "*delimiter",
    "*bus_delimiter",
    "*t_unit",
    "*c_unit",
    "*r_unit",
    "*l_unit",
    "*name_map",
    "*power_nets",
    "*ground_nets",
    "*ports",
    "*physical_ports",
    "*define",
    "*pdefine",
    "*d_net",
    "*r_net",
    "*d_pnet",
    "*r_pnet",
    "*variation_parameters",
];
/// The parts of a net.
const SECTIONS: [&str; 6] = ["*conn", "*cap", "*res", "*induc", "*end", "*v"];
/// Two values for one capacitor that differ by more are worth a message.
const SAME: f64 = 0.01;

/// A word, and where it is.
#[derive(Clone, Debug)]
struct Word<'a> {
    text: &'a str,
    at: Range<usize>,
    /// Whether it is the first one of its line.
    begins_line: bool,
}

impl Word<'_> {
    /// A keyword in lower case.
    fn keyword(&self) -> Option<String> {
        let rest = self.text.strip_prefix('*')?;
        rest.starts_with(|c: char| c.is_ascii_alphabetic()).then(|| self.text.to_ascii_lowercase())
    }
}

/// The words of a text, without comments.
#[derive(Clone)]
struct Words<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Iterator for Words<'a> {
    type Item = Word<'a>;

    fn next(&mut self) -> Option<Word<'a>> {
        let before = self.at;
        loop {
            let rest = &self.text[self.at..];
            self.at += rest.len() - rest.trim_start().len();
            let rest = &self.text[self.at..];
            let skipped = if rest.starts_with("//") {
                rest.find('\n')
            } else if rest.starts_with("/*") {
                rest.find("*/").map(|end| end + 2)
            } else {
                break;
            };
            self.at += skipped.unwrap_or(rest.len());
        }
        let (rest, start) = (&self.text[self.at..], self.at);
        let quoted = rest.strip_prefix('"').and_then(|inside| inside.find('"'));
        let length = match quoted {
            Some(end) => end + 2,
            None => rest.find(char::is_whitespace).unwrap_or(rest.len()),
        };
        self.at += length;
        let begins_line = self.text[before..start].contains('\n');
        (length > 0).then(|| Word { text: &rest[..length], at: start..self.at, begins_line })
    }
}

/// A capacitor between two nets, which the file has in both of them.
struct Coupling {
    ends: [NodeId; 2],
    /// The net that names it first, and the sum there.
    net: usize,
    first: f64,
    /// The sum in the other net.
    second: f64,
    at: Range<usize>,
}

struct Spef<'a> {
    reader: Reader,
    words: Peekable<Words<'a>>,
    corner: Corner,
    /// Names by their numbers, such as `*12`.
    names: HashMap<&'a str, &'a str>,
    farads: f64,
    ohms: f64,
    couplings: Vec<Coupling>,
    known: HashMap<[NodeId; 2], usize>,
}

pub(crate) fn read(text: &str, source: SourceId, corner: Corner) -> (Network, Vec<Diagnostic>) {
    let mut spef = Spef {
        reader: Reader::new(text, source),
        words: Words { text, at: 0 }.peekable(),
        corner,
        names: HashMap::new(),
        farads: 1e-12,
        ohms: 1.0,
        couplings: Vec::new(),
        known: HashMap::new(),
    };
    if spef.peek_keyword().is_none_or(|word| word != "*spef") {
        spef.reader.error(
            MALFORMED,
            "a SPEF file begins with `*SPEF`, and a DSPF file has lines with `*|`",
            0..0,
        );
        return (spef.reader.network, spef.reader.messages);
    }
    spef.reader.network.is_spef = true;
    while !spef.reader.stopped
        && let Some(word) = spef.words.next()
    {
        spef.statement(&word);
    }
    spef.finish()
}

impl<'a> Spef<'a> {
    fn finish(mut self) -> (Network, Vec<Diagnostic>) {
        for coupling in std::mem::take(&mut self.couplings) {
            let Coupling { ends, first, second, at, .. } = coupling;
            if second != 0.0 && (first - second).abs() > SAME * first.abs().max(second.abs()) {
                let message = format!(
                    "the two nets of this capacitor have {first:.4e} F and {second:.4e} F for it; the \
                     first value counts"
                );
                self.reader.warn(message, at);
            }
            self.reader.network.capacitors.push(Branch { ends, value: first });
        }
        self.reader.network.assign_the_rest();
        (self.reader.network, self.reader.messages)
    }

    /// The next word if it is a keyword.
    fn peek_keyword(&mut self) -> Option<String> {
        self.words.peek().and_then(Word::keyword)
    }

    /// Leaves out everything up to the next word that is one of these.
    fn skip_until(&mut self, is_end: impl Fn(&str) -> bool) {
        while let Some(word) = self.words.peek() {
            if word.keyword().is_some_and(|word| is_end(&word)) {
                return;
            }
            self.words.next();
        }
    }

    /// The next word, unless it is a keyword.
    fn value(&mut self, before: &Word<'_>, what: &str) -> Option<Word<'a>> {
        if let Some(word) = self.words.next_if(|word| word.keyword().is_none()) {
            return Some(word);
        }
        let message = format!("`{}` needs {what}", before.text);
        self.reader.error(MALFORMED, message, before.at.clone());
        None
    }

    fn statement(&mut self, word: &Word<'a>) {
        let Some(keyword) = word.keyword() else {
            let message = format!("`{}` is not expected here", word.text);
            self.reader.error(MALFORMED, message, word.at.clone());
            return self.skip_until(|word| STATEMENTS.contains(&word));
        };
        match keyword.as_str() {
            "*divider" => {
                if let Some(sign) = self.sign(word) {
                    self.reader.network.divider = sign;
                }
            }
            "*delimiter" => {
                if let Some(sign) = self.sign(word) {
                    self.reader.network.delimiter = sign;
                }
            }
            "*c_unit" => {
                let units = [("ff", 1e-15), ("pf", 1e-12), ("nf", 1e-9), ("uf", 1e-6), ("f", 1.0)];
                self.farads = self.unit(word, &units).unwrap_or(self.farads);
            }
            "*r_unit" => {
                let units = [("ohm", 1.0), ("kohm", 1e3), ("mohm", 1e6)];
                self.ohms = self.unit(word, &units).unwrap_or(self.ohms);
            }
            "*name_map" => self.name_map(),
            "*ground_nets" => {
                while let Some(name) = self.words.next_if(|word| word.keyword().is_none()) {
                    if let Some(node) = self.node(&name) {
                        self.reader.network.grounds.push(node);
                    }
                }
            }
            "*d_net" => self.net(word),
            "*r_net" | "*r_pnet" | "*d_pnet" => {
                let message = format!(
                    "a net of the kind `{}` is left out, and stays an ideal connection; only \
                     `*D_NET` is supported",
                    word.text
                );
                self.reader.warn(message, word.at.clone());
                self.skip_until(|word| word == "*end" || STATEMENTS.contains(&word));
                self.words.next_if(|word| word.text.eq_ignore_ascii_case("*end"));
            }
            "*define" | "*pdefine" => {
                let message = "the parasitics of cells in files of their own are not read";
                self.reader.warn(message, word.at.clone());
                self.skip_until(|word| STATEMENTS.contains(&word));
            }
            "*variation_parameters" => {
                let message = "variations of the process have no effect; only the values count";
                self.reader.warn(message, word.at.clone());
                self.skip_until(|word| STATEMENTS.contains(&word));
            }
            // The pins of the nets say the same as the ports.
            _ if STATEMENTS.contains(&keyword.as_str()) => {
                self.skip_until(|word| STATEMENTS.contains(&word));
            }
            _ => {
                let message = format!("there is no statement `{}` in SPEF", word.text);
                self.reader.error(MALFORMED, message, word.at.clone());
                self.skip_until(|word| STATEMENTS.contains(&word));
            }
        }
    }

    /// A single character.
    fn sign(&mut self, before: &Word<'_>) -> Option<char> {
        let word = self.value(before, "a character")?;
        let mut signs = word.text.chars();
        let found = signs.next().filter(|sign| signs.next().is_none() && !sign.is_alphanumeric());
        if found.is_none() {
            let message =
                format!("`{}` needs one character that is no letter or digit", before.text);
            self.reader.error(MALFORMED, message, word.at);
        }
        found
    }

    /// Reads `1 PF` and the like.
    fn unit(&mut self, before: &Word<'_>, units: &[(&str, f64)]) -> Option<f64> {
        let number = self.value(before, "a number and a unit")?;
        let unit = self.value(before, "a number and a unit")?;
        let factor = number.text.parse::<f64>().ok().filter(|factor| *factor > 0.0);
        let found = units.iter().find(|(name, _)| unit.text.eq_ignore_ascii_case(name));
        let (Some(factor), Some((_, size))) = (factor.filter(|factor| factor.is_finite()), found)
        else {
            let names: Vec<_> = units.iter().map(|(name, _)| name.to_uppercase()).collect();
            let message =
                format!("`{}` needs a number and one of {}", before.text, names.join(", "));
            self.reader.error(MALFORMED, message, number.at.start..unit.at.end);
            return None;
        };
        Some(factor * size)
    }

    fn name_map(&mut self) {
        while let Some(number) = self.words.next_if(|word| word.keyword().is_none()) {
            let is_number = number.text.strip_prefix('*').is_some_and(|rest| {
                !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit())
            });
            if !is_number {
                let message = "the map of names has lines such as `*12 name`";
                self.reader.error(MALFORMED, message, number.at);
                return self.skip_until(|word| STATEMENTS.contains(&word));
            }
            let Some(name) = self.value(&number, "a name") else { return };
            if self.names.insert(number.text, name.text).is_some_and(|old| old != name.text) {
                let message = format!("`{}` stands for two names", number.text);
                self.reader.error(MALFORMED, message, number.at);
            }
        }
    }

    /// The whole name of `*12`, `*12:3` or a name that stands for itself.
    fn full_name(&mut self, word: &Word<'a>) -> Option<String> {
        let delimiter = self.reader.network.delimiter;
        let Some(rest) = word.text.strip_prefix('*') else { return Some(word.text.to_owned()) };
        let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        let (number, ending) = word.text.split_at(end + 1);
        let is_complete = ending.is_empty()
            || ending.starts_with(delimiter)
            || ending.starts_with(self.reader.network.divider)
            || ending.starts_with('[');
        match self.names.get(number).filter(|_| is_complete) {
            Some(name) => Some(format!("{name}{ending}")),
            None => {
                let message = format!("the map of names has no `{number}`");
                self.reader.error(MALFORMED, message, word.at.clone());
                None
            }
        }
    }

    fn node(&mut self, word: &Word<'a>) -> Option<NodeId> {
        let name = self.full_name(word)?;
        Some(self.reader.node(&name, word.at.clone()))
    }

    /// The number that a word has for the corner.
    fn number(&mut self, word: &Word<'a>) -> Option<f64> {
        let parts: Vec<Option<f64>> = word
            .text
            .splitn(4, ':')
            .map(|part| part.parse().ok().filter(|value: &f64| value.is_finite()))
            .collect();
        let message = match (&parts[..], self.corner) {
            ([Some(value)], _)
            | ([Some(value), Some(_), Some(_)], Corner::Minimum)
            | ([Some(_), Some(value), Some(_)], Corner::Typical)
            | ([Some(_), Some(_), Some(value)], Corner::Maximum)
            | ([Some(value), Some(_)], Corner::Minimum)
            | ([Some(_), Some(value)], Corner::Maximum) => return Some(*value),
            ([Some(_), Some(_)], Corner::Typical) => {
                "of two values neither is the typical one; choose `corner=min` or `corner=max`"
                    .to_owned()
            }
            _ => format!("`{}` is not a number, and not three with `:` between them", word.text),
        };
        self.reader.error(MALFORMED, message, word.at.clone());
        None
    }

    fn net(&mut self, start: &Word<'a>) {
        let end_of_net = |word: &str| word == "*end" || STATEMENTS.contains(&word);
        let Some(name) = self.value(start, "the name of a net") else {
            return self.skip_until(end_of_net);
        };
        let total = self.value(start, "a total capacitance");
        let total = total.and_then(|word| self.number(&word));
        let node = self.node(&name);
        let (Some(node), Some(total)) = (node, total) else {
            self.skip_until(end_of_net);
            self.words.next_if(|word| word.text.eq_ignore_ascii_case("*end"));
            return;
        };
        let net = self.reader.net(node, name.at.clone());
        let mut has_capacitors = false;
        while !self.reader.stopped {
            let Some(word) = self.words.next_if(|word| {
                word.keyword().is_none_or(|word| !STATEMENTS.contains(&word.as_str()))
            }) else {
                self.reader.error(MALFORMED, "this net has no `*END`", start.at.clone());
                break;
            };
            match word.keyword().as_deref() {
                Some("*end") => break,
                // How sure the program for the extraction was.
                Some("*v") => drop(self.value(&word, "a number")),
                Some("*conn") => self.connections(net),
                Some("*cap") => {
                    has_capacitors = true;
                    self.capacitors(net);
                }
                Some("*res") => self.resistors(net),
                Some("*induc") => {
                    let message = "inductors of nets are not supported";
                    self.reader.error(UNSUPPORTED, message, word.at);
                    self.skip_until(|word| end_of_net(word) || SECTIONS.contains(&word));
                }
                _ => {
                    let message = format!("`{}` is not expected in a net", word.text);
                    self.reader.error(MALFORMED, message, word.at);
                    self.skip_until(|word| end_of_net(word) || SECTIONS.contains(&word));
                }
            }
        }
        if !has_capacitors && total != 0.0 {
            // A net may say no more than its total capacitance.
            let branch = Branch { ends: [node, NodeId::GROUND], value: total * self.farads };
            self.reader.network.capacitors.push(branch);
        }
    }

    fn connections(&mut self, net: usize) {
        while let Some(kind) = self.words.next_if(|word| {
            word.keyword().is_none_or(|word| matches!(word.as_str(), "*p" | "*i" | "*n"))
        }) {
            let Some(keyword) = kind.keyword() else {
                let message = "a connection begins with `*P`, `*I` or `*N`";
                self.reader.error(MALFORMED, message, kind.at);
                self.skip_attributes();
                continue;
            };
            let Some(name) = self.value(&kind, "the name of a pin or node") else { continue };
            let node = self.node(&name);
            if keyword == "*n" {
                if let Some(node) = node {
                    self.reader.belongs(node, net, name.at.clone());
                }
            } else if let Some(direction) = self.value(&kind, "a direction: `I`, `O` or `B`")
                && let Some(node) = node
            {
                self.add_pin(net, node, &keyword, &direction, name.at);
            }
            self.skip_attributes();
        }
    }

    fn add_pin(
        &mut self,
        net: usize,
        node: NodeId,
        keyword: &str,
        direction: &Word<'_>,
        at: Range<usize>,
    ) {
        if !["i", "o", "b"].iter().any(|known| direction.text.eq_ignore_ascii_case(known)) {
            let message = "a direction is `I`, `O` or `B`";
            return self.reader.error(MALFORMED, message, direction.at.clone());
        }
        let network = &self.reader.network;
        let kind = if keyword == "*p" {
            PinKind::Port
        } else {
            match network.name(node).rsplit_once(network.delimiter) {
                Some((instance, pin)) => PinKind::Of { instance: instance.into(), pin: pin.into() },
                None => {
                    let message = format!(
                        "a pin of an instance is written as `instance{}pin`",
                        network.delimiter
                    );
                    return self.reader.error(MALFORMED, message, at);
                }
            }
        };
        self.reader.pin(net, (node, kind), direction.text, at);
    }

    /// Leaves out the place, load, slope and cell of a pin.
    fn skip_attributes(&mut self) {
        self.skip_until(|word| {
            matches!(word, "*p" | "*i" | "*n")
                || SECTIONS.contains(&word)
                || STATEMENTS.contains(&word)
        });
    }

    /// Leaves out how a value depends on the process.
    fn skip_sensitivity(&mut self) {
        if let Some(word) = self.words.next_if(|word| word.text.eq_ignore_ascii_case("*sc")) {
            let message = "how values depend on the process has no effect";
            self.reader.warn(message, word.at);
            // The next entry begins with a whole number, these have a colon.
            while self.words.next_if(|word| word.text.contains(':')).is_some() {}
        }
    }

    /// Whether the next word is a value and ends its line. What stands before it is a node then,
    /// also when it looks like a number, as `0` or a net of SPICE called `3` do.
    fn is_last_of_line(&self) -> bool {
        let mut rest = self.words.clone();
        rest.next().is_some_and(|word| !word.begins_line && word.keyword().is_none())
            && rest.next().is_none_or(|word| word.begins_line || word.keyword().is_some())
    }

    fn capacitors(&mut self, net: usize) {
        while !self.reader.stopped
            && let Some(id) = self.words.next_if(|word| word.keyword().is_none())
        {
            let Some(first) = self.value(&id, "a node and a value") else { return };
            let Some(second) = self.value(&id, "a node and a value") else { return };
            let is_value =
                second.text.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c))
                    && !self.is_last_of_line();
            let start = first.at.start;
            let (other, value) = if is_value {
                (None, second)
            } else {
                let Some(value) = self.value(&id, "a value after its two nodes") else { return };
                (Some(second), value)
            };
            let at = start..value.at.end;
            let first = self.node(&first);
            let other = other.map(|word| self.node(&word));
            let value = self.number(&value);
            self.skip_sensitivity();
            let (Some(first), Some(value)) = (first, value) else { continue };
            let value = value * self.farads;
            match other {
                None => {
                    self.reader.belongs(first, net, at);
                    let branch = Branch { ends: [first, NodeId::GROUND], value };
                    self.reader.network.capacitors.push(branch);
                }
                Some(Some(other)) => self.couple(net, [first, other], value, at),
                Some(None) => {}
            }
        }
    }

    /// Adds a capacitor between two nodes. The net of the other node lists it, too.
    fn couple(&mut self, net: usize, ends: [NodeId; 2], value: f64, at: Range<usize>) {
        let is_own = |node: NodeId| self.reader.network.net_of(node) == Some(net);
        let own = if is_own(ends[1]) && !is_own(ends[0]) { ends[1] } else { ends[0] };
        self.reader.belongs(own, net, at.clone());
        let key = [ends[0].min(ends[1]), ends[0].max(ends[1])];
        if let Some(&known) = self.known.get(&key) {
            let coupling = &mut self.couplings[known];
            if coupling.net == net {
                coupling.first += value;
            } else {
                coupling.second += value;
            }
            return;
        }
        self.known.insert(key, self.couplings.len());
        self.couplings.push(Coupling { ends, net, first: value, second: 0.0, at });
    }

    fn resistors(&mut self, net: usize) {
        while !self.reader.stopped
            && let Some(id) = self.words.next_if(|word| word.keyword().is_none())
        {
            let what = "two nodes and a value";
            let Some(first) = self.value(&id, what) else { return };
            let Some(second) = self.value(&id, what) else { return };
            let Some(value) = self.value(&id, what) else { return };
            let ends = [self.node(&first), self.node(&second)];
            let ohms = self.number(&value);
            self.skip_sensitivity();
            if let ([Some(a), Some(b)], Some(ohms)) = (ends, ohms) {
                let at = first.at.start..value.at.end;
                self.reader.resistor(net, [a, b], ohms * self.ohms, at);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_have_places_and_no_comments() {
        let text = "a // b\n /* c\n d */ \"e f\"\t*g/* h \"i";
        let words: Vec<_> = Words { text, at: 0 }.collect();
        let texts: Vec<_> = words.iter().map(|word| word.text).collect();
        assert_eq!(texts, ["a", "\"e f\"", "*g/*", "h", "\"i"]);
        assert!(words.iter().all(|word| &text[word.at.clone()] == word.text));
    }
}
