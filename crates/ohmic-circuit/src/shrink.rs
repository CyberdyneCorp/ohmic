//! `.option rcfreq`: takes resistors and capacitors out of the circuit that the results do not
//! need, see `DESIGN.md` of `ohmic-parasitics`.
//!
//! Plain resistors and capacitors wait here with the names of their nodes, so that a node only
//! becomes an unknown when something else needs it.

use std::collections::{HashMap, HashSet};

use ohmic_base::Unknown;
use ohmic_device::{ElementKind, ElementSpec, Layout as _, ParamSet};
use ohmic_parasitics::{Limits, Mesh, Part, reduce};
use ohmic_syntax::{Value, Word};

use crate::args::Positional;
use crate::code;
use crate::elaborate::{Elaborator, ElementInfo};
use crate::link::Link;
use crate::scope::ScopeId;

/// The names of the options, which take a number.
pub(crate) const NAMES: [&str; 2] = ["rcfreq", "rcerror"];
/// The error without `.option rcerror`.
const USUAL_ERROR: f64 = 0.05;

/// What `.option rcfreq` did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reduction {
    /// The highest frequency in hertz for which the bound holds.
    pub frequency: f64,
    /// The bound of the relative error of the admittance that the rest of the circuit sees.
    pub error: f64,
    /// Plain resistors and capacitors in the netlist and its files.
    pub before: usize,
    /// Those that are left, or took their place.
    pub after: usize,
    /// Nodes that are not in the circuit any more.
    pub nodes: usize,
}

/// A resistor or a capacitor that waits.
struct Waiting {
    name: String,
    ends: [u32; 2],
    is_resistor: bool,
    value: f64,
    info: ElementInfo,
}

/// The options, and what waits.
#[derive(Default)]
pub(crate) struct Shrink {
    frequency: Option<f64>,
    error: Option<f64>,
    /// The scripts of the netlist, in which nodes can be named.
    pub(crate) script: Vec<String>,
    pub(crate) outcome: Option<Reduction>,
    /// The names of nodes by number, from 1 on. Ground is 0.
    names: Vec<String>,
    numbers: HashMap<String, u32>,
    parts: Vec<Waiting>,
}

impl Shrink {
    pub(crate) const fn is_on(&self) -> bool {
        self.frequency.is_some()
    }

    /// Takes over an option whose value was checked.
    pub(crate) fn set(&mut self, option: &str, number: f64) {
        match option {
            "rcfreq" => self.frequency = Some(number).filter(|number| *number > 0.0),
            _ => self.error = Some(number),
        }
    }

    fn number(&mut self, name: &str) -> u32 {
        if let Some(&number) = self.numbers.get(name) {
            return number;
        }
        self.names.push(name.to_owned());
        let number = self.names.len() as u32;
        self.numbers.insert(name.to_owned(), number);
        number
    }
}

/// The words of a statement or a script that can be names of nodes or elements.
fn add_words(text: &str, path: &str, words: &mut HashSet<String>) {
    let text = text.to_ascii_lowercase();
    let is_between = |c: char| c.is_whitespace() || "(),='\"{};".contains(c);
    let is_operator = |c: char| "@[]+-*/<>&|!?:^".contains(c);
    for word in text.split(is_between).filter(|word| !word.is_empty()) {
        // A name such as `net[3]` is a name, and `@r1[i]` contains one.
        for word in std::iter::once(word).chain(word.split(is_operator)) {
            if !word.is_empty() {
                words.insert(word.to_owned());
                if !path.is_empty() {
                    words.insert(format!("{path}{word}"));
                }
            }
        }
    }
}

impl Elaborator {
    /// Lets a plain resistor or capacitor wait. Returns whether it does.
    pub(crate) fn let_wait(
        &mut self,
        scope: ScopeId,
        (name, info): (&str, ElementInfo),
        args: &Positional,
    ) -> Option<bool> {
        let is_possible = self.shrink.is_on()
            && self.overlays.is_empty()
            && self.scopes[scope].multiplier == 1.0
            && args.len() == 3;
        let (Some(Value::Word(first)), Some(Value::Word(second)), Some(Value::Word(value))) =
            (args.peek(0), args.peek(1), args.peek(2))
        else {
            return Some(false);
        };
        if !is_possible || self.scopes.has_model(scope, &value.text) {
            return Some(false);
        }
        let number = self.scopes.dialect.parse_number(&value.text);
        let is_good = |value: f64| value > 0.0 || info.letter == 'c' && value == 0.0;
        let Some(value) = number.filter(|value| value.is_finite() && is_good(*value)) else {
            return Some(false);
        };
        self.register(ElementInfo { terminals: 2, ..info }, name)?;
        let ends = [first, second].map(|word| self.waiting_node(scope, word));
        self.wait(name.to_owned(), ends, value, info);
        Some(true)
    }

    fn waiting_node(&mut self, scope: ScopeId, word: &Word) -> u32 {
        self.note_node(scope, word);
        let found = self.locate(scope, &word.text);
        self.number_of(found)
    }

    /// The number of a node, or of a name that is none yet.
    fn number_of(&mut self, found: Result<Unknown, String>) -> u32 {
        match found {
            Ok(node) if node.is_ground() => 0,
            Ok(node) => self.shrink.number(self.layout.name(node)),
            Err(name) => self.shrink.number(&name),
        }
    }

    /// Lets a part of a file wait.
    pub(crate) fn let_part_wait(
        &mut self,
        name: String,
        ends: [Result<Unknown, String>; 2],
        value: f64,
        info: ElementInfo,
    ) -> Option<()> {
        self.register(info, &name)?;
        let ends = ends.map(|end| self.number_of(end));
        self.wait(name, ends, value, info);
        Some(())
    }

    fn wait(&mut self, name: String, ends: [u32; 2], value: f64, info: ElementInfo) {
        let is_resistor = info.letter == 'r';
        self.shrink.parts.push(Waiting { name, ends, is_resistor, value, info });
    }

    /// Adds what waits to the circuit, or less in its place.
    pub(crate) fn finish_waiting(&mut self) {
        let Some(frequency) = self.shrink.frequency else { return };
        let limits = Limits { frequency, error: self.shrink.error.unwrap_or(USUAL_ERROR) };
        let parts = std::mem::take(&mut self.shrink.parts);
        let words = self.mentioned_words();
        let is_named = |name: &str| {
            words.contains(name) || name.contains('\\') && words.contains(&name.replace('\\', ""))
        };
        let before = parts.len();
        // What a statement names stays as it is.
        let names = std::mem::take(&mut self.shrink.names);
        let is_named_node =
            |end: &u32| (*end as usize).checked_sub(1).is_some_and(|index| is_named(&names[index]));
        // A capacitor of 0 F can be all that a named node has.
        let (named, parts): (Vec<_>, Vec<_>) = parts.into_iter().partition(|part| {
            is_named(&part.name) || part.value == 0.0 && part.ends.iter().any(is_named_node)
        });
        let mut keep = vec![true];
        keep.extend(names.iter().map(|name| self.nodes.contains_key(name) || is_named(name)));
        for end in named.iter().flat_map(|part| part.ends) {
            keep[end as usize] = true;
        }
        let mesh_part = |part: &Waiting| {
            let (conductance, capacitance) =
                if part.is_resistor { (1.0 / part.value, 0.0) } else { (0.0, part.value) };
            Part { ends: part.ends, conductance, capacitance }
        };
        let mesh = Mesh { keep, parts: parts.iter().map(mesh_part).collect() };
        let reduced = reduce(&mesh, limits);
        let mut after = named.len();
        let is_reduced = reduced.eliminated > 0;
        let old = if is_reduced { &[][..] } else { &parts };
        after += old.len();
        for part in named.iter().chain(old) {
            self.elements.remove(&part.name);
            self.put(
                &names,
                part.name.clone(),
                part.ends,
                (part.is_resistor, part.value),
                part.info,
            );
        }
        if is_reduced {
            for part in &parts {
                self.elements.remove(&part.name);
            }
            let Some(first) = parts.first() else { return };
            let info = ElementInfo::hidden(first.info.span);
            for (index, part) in reduced.parts.iter().enumerate() {
                let values = [(true, part.conductance), (false, part.capacitance)];
                for (is_resistor, value) in values.into_iter().filter(|(_, value)| *value > 0.0) {
                    let name = format!("{}#rc{}", if is_resistor { 'r' } else { 'c' }, index + 1);
                    let value = if is_resistor { 1.0 / value } else { value };
                    self.put(&names, name, part.ends, (is_resistor, value), info);
                    after += 1;
                }
            }
        }
        let (error, nodes) = (reduced.error, reduced.eliminated);
        self.shrink.outcome = Some(Reduction { frequency, error, before, after, nodes });
    }

    /// The words that statements, scripts and expressions of elements contain.
    fn mentioned_words(&self) -> HashSet<String> {
        let mut words = HashSet::new();
        for (scope, command) in self.requests.waiting() {
            add_words(&command.text, &self.scopes[*scope].path, &mut words);
        }
        for line in &self.shrink.script {
            add_words(line, "", &mut words);
        }
        for draft in &self.drafts {
            if let Link::Expression { scope, expr, .. } = &draft.link {
                let path = &self.scopes[*scope].path;
                // The argument of a function can be the name of a node.
                for name in expr.voltages().chain(expr.devices()).chain(expr.names()) {
                    words.insert(name.to_owned());
                    words.insert(format!("{path}{name}"));
                }
            }
        }
        words
    }

    /// Adds one resistor or capacitor with its nodes.
    fn put(
        &mut self,
        names: &[String],
        name: String,
        ends: [u32; 2],
        (is_resistor, value): (bool, f64),
        info: ElementInfo,
    ) {
        let terminals = ends.map(|end| {
            let Some(index) = (end as usize).checked_sub(1) else { return Unknown::GROUND };
            let name = &names[index];
            if let Some(&known) = self.nodes.get(name) {
                return known;
            }
            let node = self.layout.node(name);
            self.nodes.insert(name.clone(), node);
            node
        });
        let value = Some(value);
        let kind = if is_resistor {
            ElementKind::Resistor { value }
        } else {
            ElementKind::Capacitor { value }
        };
        let params = ParamSet::default();
        let spec = ElementSpec { name, kind, terminals: terminals.to_vec(), model: None, params };
        // The number of elements does not grow, so that no limit stops this.
        let _ = self.add(info, spec, Link::None);
    }

    /// Turns the reduction off where it would change what was asked for.
    pub(crate) fn check_shrink(&mut self, has_sensitivity: bool, span: ohmic_base::Span) {
        let mut first_words =
            self.shrink.script.iter().filter_map(|line| line.split_whitespace().next());
        let has_sensitivity =
            has_sensitivity || first_words.any(|word| word.eq_ignore_ascii_case("sens"));
        let reason = if self.follows_ports {
            Some("`.probe`, which needs the current of every element")
        } else if self.requests.current_option.is_some() {
            Some("`savecurrents`, which has a result for every element")
        } else if has_sensitivity {
            Some("`.sens`, which has a result for every element")
        } else if self.additions.has_shunts() {
            Some("`rshunt` and `cshunt`, which add to every node")
        } else {
            None
        };
        if let Some(reason) = reason.filter(|_| self.shrink.is_on()) {
            let message = format!("`rcfreq` has no effect together with {reason}");
            self.scopes.warn(code::OPTION_IGNORED, message, span);
            self.shrink.frequency = None;
        }
        if self.shrink.error.is_some() && self.shrink.frequency.is_none() && reason.is_none() {
            let message = "`rcerror` has no effect without `rcfreq`, the highest frequency";
            self.scopes.warn(code::OPTION_IGNORED, message, span);
        }
    }
}
