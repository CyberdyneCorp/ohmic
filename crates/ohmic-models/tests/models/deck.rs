//! Reads the small part of the SPICE syntax that the tests need.
//!
//! It panics on anything it does not know: a mistake in a deck is a mistake in a test.

use std::collections::HashMap;
use std::sync::Arc;

use ohmic_base::Unknown;
use ohmic_device::{
    CircuitLayout, ElementKind, ElementSpec, Layout, ModelCard, ParamSet, ParamValue, SourceSpec,
};

/// Elements of a deck and the layout that knows their nodes.
pub(crate) struct Deck {
    pub(crate) elements: Vec<ElementSpec>,
    pub(crate) layout: CircuitLayout,
}

/// A number with an optional SPICE scale factor.
pub(crate) fn number(text: &str) -> f64 {
    let end = text
        .char_indices()
        .find(|&(at, c)| {
            let exponent = c == 'e'
                && text[at + 1..].starts_with(|c: char| c.is_ascii_digit() || c == '+' || c == '-');
            let sign = (c == '+' || c == '-') && (at == 0 || text[..at].ends_with('e'));
            !(c.is_ascii_digit() || c == '.' || exponent || sign)
        })
        .map_or(text.len(), |(at, _)| at);
    let scale = match &text[end..] {
        "" => 1.0,
        "meg" => 1e6,
        "k" => 1e3,
        "m" => 1e-3,
        "u" => 1e-6,
        "n" => 1e-9,
        "p" => 1e-12,
        "f" => 1e-15,
        other => panic!("unknown suffix `{other}` in `{text}`"),
    };
    text[..end].parse::<f64>().unwrap_or_else(|_| panic!("`{text}` is not a number")) * scale
}

/// Reads `name=value` pairs, flags, and one leading bare number called `bare`.
fn parameters(words: &[&str], bare: &str) -> ParamSet {
    let mut set = ParamSet::default();
    for word in words {
        match word.split_once('=') {
            Some((name, list)) if list.contains(',') => {
                set.set(name, ParamValue::List(list.split(',').map(number).collect()));
            }
            Some((name, value)) => set.set(name, ParamValue::Number(number(value))),
            None if word.starts_with(|c: char| c.is_ascii_digit()) => {
                set.set(bare, ParamValue::Number(number(word)));
            }
            None => set.set(*word, ParamValue::Number(1.0)),
        }
    }
    set
}

struct Parser {
    layout: CircuitLayout,
    models: HashMap<String, Arc<ModelCard>>,
    lines: HashMap<String, Vec<String>>,
}

impl Parser {
    /// What follows the nodes: an optional model, then parameters.
    fn tail(&self, words: &[&str], bare: &str) -> (Option<Arc<ModelCard>>, ParamSet) {
        match words.first().and_then(|name| self.models.get(*name)) {
            Some(card) => (Some(Arc::clone(card)), parameters(&words[1..], bare)),
            None => (None, parameters(words, bare)),
        }
    }

    fn inductance(&self, name: &str) -> f64 {
        number(&self.lines[name][3])
    }

    fn kind(&mut self, words: &[&str]) -> (ElementKind, usize) {
        let last = |at: usize| number(words[at]);
        let pair = |parser: &mut Self| [3, 4].map(|at| parser.layout.node(words[at]));
        let leading = |at: usize| {
            words.get(at).filter(|w| w.starts_with(|c: char| c.is_ascii_digit())).map(|w| number(w))
        };
        match words[0].as_bytes()[0] {
            b'r' => (ElementKind::Resistor { value: leading(3) }, 3 + leading(3).iter().len()),
            b'c' => (ElementKind::Capacitor { value: leading(3) }, 3 + leading(3).iter().len()),
            b'l' => (ElementKind::Inductor { value: last(3) }, 4),
            b'k' => {
                let branches = [1, 2].map(|at| self.layout.branch(words[at]));
                let product = self.inductance(words[1]) * self.inductance(words[2]);
                (ElementKind::Coupling { branches, mutual: last(3) * product.sqrt() }, 4)
            }
            b'v' | b'i' => {
                let mut source = SourceSpec { dc: Some(last(3)), ..SourceSpec::default() };
                if words.get(4) == Some(&"ac") {
                    source.ac_magnitude = Some(last(5));
                }
                let voltage = words[0].starts_with('v');
                let make =
                    if voltage { ElementKind::VoltageSource } else { ElementKind::CurrentSource };
                (make(Box::new(source)), if words.get(4) == Some(&"ac") { 6 } else { 4 })
            }
            b'e' => (ElementKind::Vcvs { control: pair(self), gain: last(5) }, 6),
            b'g' => (ElementKind::Vccs { control: pair(self), gain: last(5) }, 6),
            b'f' => {
                let control = self.layout.branch(words[3]);
                (ElementKind::Cccs { control, gain: last(4) }, 5)
            }
            b'h' => {
                let control = self.layout.branch(words[3]);
                (ElementKind::Ccvs { control, gain: last(4) }, 5)
            }
            b's' => (ElementKind::VoltageSwitch { control: pair(self) }, 5),
            b'w' => {
                let control = self.layout.branch(words[3]);
                (ElementKind::CurrentSwitch { control }, 4)
            }
            b'd' => (ElementKind::Diode, 3),
            b'j' => (ElementKind::Jfet, 4),
            b'z' if self.models[words[4]].kind == "nigbt" => (ElementKind::Igbt, 4),
            b'z' => (ElementKind::Mesfet, 4),
            b'b' => (ElementKind::Gasfet, 4),
            // A power MOSFET has three nodes, or five with `thermal`.
            b'm' => {
                let model = (4..=6).find(|&at| self.models.contains_key(words[at]));
                (ElementKind::Mosfet, model.expect("a transistor needs a model"))
            }
            // The substrate and, for some models, the temperature are optional.
            b'q' => {
                let model = (4..=6).find(|&at| self.models.contains_key(words[at]));
                (ElementKind::Bjt, model.expect("a transistor needs a model"))
            }
            _ => panic!("unknown element `{}`", words[0]),
        }
    }

    fn element(&mut self, words: &[&str]) -> ElementSpec {
        let (kind, used) = self.kind(words);
        let nodes = match kind {
            ElementKind::Coupling { .. } => 0,
            ElementKind::Diode
            | ElementKind::Bjt
            | ElementKind::Jfet
            | ElementKind::Mesfet
            | ElementKind::Gasfet
            | ElementKind::Igbt
            | ElementKind::Mosfet => used - 1,
            _ => 2,
        };
        let terminals: Vec<Unknown> =
            words[1..=nodes].iter().map(|node| self.layout.node(node)).collect();
        let (model, params) = self.tail(&words[used..], "area");
        ElementSpec { name: words[0].to_owned(), kind, terminals, model, params }
    }
}

impl Deck {
    /// Reads elements and `.model` cards. Comments and other dot commands are skipped.
    pub(crate) fn parse(text: &str) -> Self {
        let clean = text.replace(['(', ')'], " ").to_lowercase();
        let lines: Vec<Vec<&str>> = clean
            .lines()
            .filter(|line| !line.starts_with('*'))
            .map(|line| line.split_whitespace().collect())
            .filter(|words: &Vec<&str>| !words.is_empty())
            .collect();
        let mut parser =
            Parser { layout: CircuitLayout::new(), models: HashMap::new(), lines: HashMap::new() };
        for words in &lines {
            parser.lines.insert(words[0].to_owned(), words.iter().map(|&w| w.to_owned()).collect());
            if words[0] == ".model" {
                let (name, kind) = (words[1].to_owned(), words[2].to_owned());
                let params = parameters(&words[3..], "area");
                parser
                    .models
                    .insert(name.clone(), Arc::new(ModelCard { name, kind, params, bin: None }));
            }
        }
        let elements = lines
            .iter()
            .filter(|words| !words[0].starts_with('.'))
            .map(|words| parser.element(words))
            .collect();
        Self { elements, layout: parser.layout }
    }
}
