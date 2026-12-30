//! The IBIS files that buffers of a netlist name.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use ohmic_base::{Diagnostic, Severity, SourceId, Span};
use ohmic_ibis::{
    Behaviour, Choice, Column, Component, File, INCOMPLETE, Joint, LEFT_OUT, LeftOut, Model, Pair,
    Pin,
};
use ohmic_syntax::{Arg, Card, Element, Node, Statement, Value, parse_blocks};

/// The parameter with the name of the file.
pub(crate) const FILE: &str = "file";

/// A file that has been read.
#[derive(Debug)]
pub(crate) struct Chip {
    pub(crate) source: SourceId,
    pub(crate) file: File,
    /// What is only of interest to those who use the part that it is about.
    remarks: Vec<Diagnostic>,
}

/// All files.
#[derive(Clone, Debug, Default)]
pub(crate) struct Chips {
    /// By their identity.
    known: HashMap<PathBuf, Arc<Chip>>,
    /// By the source of a statement and the name that it writes. A file belongs to the folder
    /// of the netlist that names it.
    named: HashMap<(u32, String), Arc<Chip>>,
}

impl Chips {
    /// The file that the statement at `span` means.
    pub(crate) fn get(&self, span: Span, name: &str) -> Option<Arc<Chip>> {
        self.named.get(&(span.source.0, name.to_owned())).cloned()
    }

    /// Whether the file has been read. If so, the name now means it.
    pub(crate) fn knows(&mut self, span: Span, name: &str, identity: &PathBuf) -> bool {
        let Some(chip) = self.known.get(identity).cloned() else { return false };
        self.named.insert((span.source.0, name.to_owned()), chip);
        true
    }

    /// Reads a file. Returns what is wrong with all of it.
    pub(crate) fn add(
        &mut self,
        (span, name): (Span, &str),
        identity: PathBuf,
        text: &str,
        source: SourceId,
    ) -> Vec<Diagnostic> {
        let (file, messages) = ohmic_ibis::read(text, source);
        let is_mistake = |message: &Diagnostic| {
            message.severity == Severity::Error && message.code != INCOMPLETE
        };
        let (mistakes, remarks) = messages.into_iter().partition(is_mistake);
        self.known.insert(identity.clone(), Arc::new(Chip { source, file, remarks }));
        self.knows(span, name, &identity);
        mistakes
    }
}

impl Chip {
    /// What the reader has said about a part.
    fn remarks(&self, place: Span) -> impl Iterator<Item = &Diagnostic> {
        self.remarks.iter().filter(move |remark| contains(place, remark.span))
    }

    /// What those have to know who use a model.
    pub(crate) fn about_model(&self, model: &Model) -> Vec<Diagnostic> {
        let left_out = model.left_out.iter().map(LeftOut::warning);
        self.remarks(model.place).cloned().chain(left_out).collect()
    }

    /// What those have to know who use a pin, or a pair of them: nothing about the other pins.
    pub(crate) fn about_pins(
        &self,
        component: &Component,
        pins: &[&Pin],
        pair: Option<&Pair>,
    ) -> Vec<Diagnostic> {
        let is_used = |name: &String| pins.iter().any(|pin| pin.name == *name);
        let is_inside = |joint: &Joint| pair.is_some() && joint.pins.iter().all(is_used);
        let others = component.pins.iter().filter(|pin| !is_used(&pin.name)).map(|pin| pin.place);
        let other_pairs = component.pairs.iter().filter(|one| pair != Some(one));
        let other_joints = component.joints.iter().filter(|joint| !is_inside(joint));
        let not_used: Vec<Span> = others
            .chain(other_pairs.map(|pair| pair.place))
            .chain(other_joints.clone().map(|joint| joint.place))
            .collect();
        let own = self.remarks(component.place);
        let own = own.filter(|remark| !not_used.iter().any(|place| contains(*place, remark.span)));
        let left_out = component.left_out.iter().map(LeftOut::warning);
        let joints = other_joints.filter(|joint| joint.pins.iter().any(is_used));
        own.cloned().chain(left_out).chain(joints.map(|joint| self.without_joint(joint))).collect()
    }

    /// Says that something between two pins is missing, which changes the voltages at both.
    fn without_joint(&self, joint: &Joint) -> Diagnostic {
        let [first, second] = &joint.pins;
        let (what, help) = match self.file.resistance(joint, Column::Typical) {
            Ok(ohms) => (
                format!("a resistor of {ohms} ohms"),
                "write it into the netlist, or use `pair=` if the two pins are one",
            ),
            Err(reason) => (reason, "write what it contains into the netlist"),
        };
        let message = format!(
            "the chip connects the pins `{first}` and `{second}`, and this is missing here: {what}"
        );
        Diagnostic::warning(LEFT_OUT, message, joint.place).with_help(help.to_owned())
    }

    /// The conductance between the pins of a pair in siemens, and what is said about parts of it
    /// that are more than resistors.
    pub(crate) fn between(
        &self,
        component: &Component,
        pair: &Pair,
        column: Column,
    ) -> (f64, Vec<Diagnostic>) {
        let mut siemens = 0.0;
        let mut remarks = Vec::new();
        for joint in component.joints_in(pair) {
            match self.file.resistance(joint, column) {
                Ok(ohms) => {
                    siemens += 1.0 / ohms;
                    remarks.extend(self.first_of_several(joint));
                }
                Err(_) => remarks.push(self.without_joint(joint)),
            }
        }
        (siemens, remarks)
    }

    /// Says that a selector leaves open what lies between two pins.
    fn first_of_several(&self, joint: &Joint) -> Option<Diagnostic> {
        let selector = self.file.selector(&joint.model)?;
        let is_open = self.file.model(&joint.model).is_none() && selector.choices.len() > 1;
        let (first, _) = selector.choices.first().filter(|_| is_open)?;
        let message = format!(
            "between the pins `{}` and `{}` the chip can have several models; the first one, \
             `{first}`, is used",
            joint.pins[0], joint.pins[1]
        );
        Some(Diagnostic::warning(LEFT_OUT, message, joint.place))
    }
}

const fn contains(place: Span, span: Span) -> bool {
    span.start >= place.start && span.end <= place.end
}

/// The name of the IBIS file of a buffer, and its place.
pub(crate) fn file_of(card: &Card) -> Option<(String, Span)> {
    let text = card.text().as_bytes();
    let starts = text.first().is_some_and(|letter| letter.eq_ignore_ascii_case(&b'b'));
    if !starts || !text.windows(FILE.len()).any(|word| word.eq_ignore_ascii_case(FILE.as_bytes())) {
        return None;
    }
    // Mistakes are reported when the whole netlist is read.
    let tree = parse_blocks([card]);
    let Some(Node::Statement(Statement::Element(element))) = tree.nodes.first() else {
        return None;
    };
    file_in(element)
}

fn file_in(element: &Element) -> Option<(String, Span)> {
    if has(element, "v") || has(element, "i") {
        return None;
    }
    element.args.iter().find_map(|arg| match arg {
        Arg::Assign(key, values) if key.name.text == FILE && key.arguments.is_empty() => {
            match values.as_slice() {
                [Value::Text(name, span)] => Some((name.clone(), *span)),
                _ => None,
            }
        }
        _ => None,
    })
}

fn has(element: &Element, name: &str) -> bool {
    element.args.iter().any(|arg| matches!(arg, Arg::Assign(key, _) if key.name.text == name))
}

/// The behaviours that have been prepared, by file, model and corner. `None` stands for one with
/// a mistake that has been reported.
pub(crate) type Behaviours = HashMap<(SourceId, String, Choice), Option<Arc<Behaviour>>>;
