//! `T` of `PSpice` with losses, and the `K` that couples such lines.
//!
//! The source is the `PSpice` Reference Guide, "Transmission line" and
//! "Transmission line coupling".

use std::sync::Arc;

use ohmic_base::{Span, Unknown};
use ohmic_device::{ModelCard, ParamSet, ParamValue};
use ohmic_event::{LineInstance, LineLaw};
use ohmic_syntax::Word;

use super::rlgc::Rlgc;
use super::{Accepted, NOTHING, Parts};
use crate::code;
use crate::elaborate::Elaborator;
use crate::scope::ScopeId;
use crate::vendor_model::{GROWING_CONDUCTANCE, GROWING_RESISTANCE};

/// What makes a line one with losses.
const PER_LENGTH: [&str; 5] = ["len", "r", "l", "g", "c"];
const NAMES: Accepted = Accepted {
    numbers: &["z0", "zo", "td", "f", "nl", "len", "r", "l", "g", "c"],
    lists: &["ic"],
    flags: &[],
};
/// The largest system of lines in `PSpice`.
const MOST_LINES: usize = 10;

/// A `K` between two lines.
#[derive(Clone, Debug)]
pub(crate) struct LineCoupling {
    scope: ScopeId,
    /// The name of the `K` with its path.
    name: String,
    span: Span,
    lines: [Word; 2],
    /// Henries and farads per unit of length.
    inductance: f64,
    capacitance: f64,
}

/// Whether a `K` names lines, not inductors.
pub(super) fn couples_lines(parts: &Parts<'_>) -> bool {
    parts.args.positional.word(0).is_some_and(|name| name.starts_with('t'))
}

impl Elaborator {
    /// `tname a b c d [model [length]] name=value ...`.
    pub(super) fn pspice_line(&mut self, mut parts: Parts<'_>, nodes: [Unknown; 4]) -> Option<()> {
        let mut params = ParamSet::default();
        if parts.args.positional.len() > 0 {
            let word = self.next_word(&mut parts)?;
            let card = self.scopes.model(parts.scope, &word, &["trn"])?;
            for (name, value) in card.params.iter() {
                let is_growing = [GROWING_RESISTANCE, GROWING_CONDUCTANCE].contains(&name);
                if !is_growing && !NAMES.numbers.contains(&name) && !NAMES.lists.contains(&name) {
                    let message = format!("the model type `trn` has no parameter `{name}`");
                    self.scopes.error(code::UNKNOWN_PARAMETER, message, word.span);
                    return None;
                }
                params.set(name, value.clone());
            }
        }
        if parts.args.positional.len() > 0 {
            let length = self.next_number(&mut parts)?;
            params.set("len", ParamValue::Number(length));
        }
        for (key, values) in std::mem::take(&mut parts.args.assigned) {
            let scope = parts.scope;
            match self.scopes.set_growing_loss(scope, &key.name, values, &mut params) {
                None => parts.args.assigned.push((key, values)),
                Some(true) => {}
                Some(false) => return None,
            }
        }
        let own = self.params(&mut parts, &NAMES)?;
        for (name, value) in own.iter() {
            params.set(name, value.clone());
        }
        if !PER_LENGTH.iter().any(|name| params.get(name).is_some()) {
            return self.ideal_line(parts, nodes, &params);
        }
        if ["z0", "zo", "td", "f", "nl"].iter().any(|name| params.get(name).is_some()) {
            let message = "a line has either `z0` with `td` or `f`, or `len` with `r`, `l`, `g` \
                           and `c`";
            self.scopes.error(code::BAD_VALUE, message, parts.span);
            return None;
        }
        if params.number("len").is_none() {
            self.scopes.error(code::INCOMPLETE_ELEMENT, "this line needs `len`", parts.span);
            return None;
        }
        let mut card = ModelCard {
            name: parts.name.clone(),
            kind: "txl".to_owned(),
            params: ParamSet::default(),
            bin: None,
        };
        for name in &PER_LENGTH[1..] {
            card.params.set(*name, ParamValue::Number(params.number(name).unwrap_or(0.0)));
        }
        for (name, growing) in [("rs", GROWING_RESISTANCE), ("gd", GROWING_CONDUCTANCE)] {
            if let Some(value) = params.number(growing).filter(|&value| value != 0.0) {
                card.params.set(name, ParamValue::Number(value));
            }
        }
        self.finish_line(parts, nodes, LineLaw::Lossy(Arc::new(card)), &params)
    }

    /// `kname tname tname lm=... cm=...`.
    pub(super) fn line_coupling(&mut self, mut parts: Parts<'_>) -> Option<()> {
        const NAMES: Accepted = Accepted { numbers: &["lm", "cm"], ..NOTHING };
        let lines = [self.next_word(&mut parts)?, self.next_word(&mut parts)?];
        let params = self.params(&mut parts, &NAMES)?;
        let (Some(inductance), Some(capacitance)) = (params.number("lm"), params.number("cm"))
        else {
            let message = "a coupling of lines needs `lm` and `cm`";
            self.scopes.error(code::INCOMPLETE_ELEMENT, message, parts.span);
            return None;
        };
        let info = self.line_info(&parts);
        self.register(info, &parts.name)?;
        self.line_couplings.push(LineCoupling {
            scope: parts.scope,
            name: parts.name,
            span: parts.span,
            lines,
            inductance,
            capacitance: capacitance.abs(),
        });
        Some(())
    }

    /// Puts the lines that a `K` couples together. Failures were reported.
    pub(crate) fn couple_lines(&mut self) {
        let couplings = std::mem::take(&mut self.line_couplings);
        let mut pairs = Vec::new();
        for coupling in &couplings {
            match self.coupled_pair(coupling) {
                Some(pair) if pairs.contains(&pair) => {
                    let message = "another `K` couples these lines already";
                    self.scopes.error(code::DUPLICATE_ELEMENT, message, coupling.span);
                    return;
                }
                Some(pair) => pairs.push(pair),
                None => return,
            }
        }
        let couplings: Vec<_> = pairs.into_iter().zip(&couplings).collect();
        let mut systems = Vec::new();
        for system in systems_of(&couplings) {
            match self.system(&system, &couplings) {
                Some(line) => systems.push(line),
                None => return,
            }
        }
        let is_coupled = |index| couplings.iter().any(|(pair, _)| pair.contains(&index));
        let lines = std::mem::take(&mut self.lines).into_iter().enumerate();
        let alone = lines.filter(|(index, _)| !is_coupled(*index)).map(|(_, line)| line);
        self.lines = alone.chain(systems).collect();
    }

    /// The numbers of both lines, the smaller one first.
    fn coupled_pair(&mut self, coupling: &LineCoupling) -> Option<[usize; 2]> {
        let path = self.scopes[coupling.scope].path.clone();
        let mut pair = [0; 2];
        for (word, place) in coupling.lines.iter().zip(&mut pair) {
            let name = format!("{path}{}", word.text);
            let Some(index) = self.lines.iter().position(|line| line.name == name) else {
                let message = format!("there is no line `{}`", word.text);
                let error = ohmic_base::Diagnostic::error(code::BAD_REFERENCE, message, word.span);
                self.missing(error);
                return None;
            };
            if !matches!(self.lines[index].law, LineLaw::Lossy(_)) {
                let message = "a coupled line needs `len`, `l` and `c` in place of `z0` and `td`";
                self.scopes.error(code::BAD_REFERENCE, message, word.span);
                return None;
            }
            *place = index;
        }
        pair.sort_unstable();
        if pair[0] == pair[1] {
            let message = "a line cannot be coupled to itself";
            self.scopes.error(code::BAD_REFERENCE, message, coupling.span);
            return None;
        }
        Some(pair)
    }

    /// Lines with their couplings as one line with several conductors.
    fn system(
        &mut self,
        members: &[usize],
        couplings: &[([usize; 2], &LineCoupling)],
    ) -> Option<LineInstance> {
        let ours = || couplings.iter().filter(|(pair, _)| members.contains(&pair[0]));
        let (_, first) = ours().next()?;
        let lines: Vec<&LineInstance> = members.iter().map(|&index| &self.lines[index]).collect();
        if let Some(message) = misfit(&lines) {
            self.scopes.error(code::BAD_VALUE, message, first.span);
            return None;
        }
        let mut matrices = Rlgc::zero(lines.len());
        for (i, line) in lines.iter().enumerate() {
            let own = |name| line.law.card().and_then(|card| card.params.number(name));
            let own = |name| own(name).unwrap_or(0.0);
            matrices.resistance.add(i, i, own("r"));
            matrices.inductance.add(i, i, own("l"));
            matrices.conductance.add(i, i, own("g"));
            matrices.capacitance.add(i, i, own("c"));
            matrices.skin.add(i, i, own("rs"));
            matrices.leak.add(i, i, own("gd"));
        }
        for (pair, coupling) in ours() {
            let place = |index| members.iter().position(|member| *member == index);
            let [Some(i), Some(j)] = pair.map(place) else { continue };
            matrices.inductance.add(i, j, coupling.inductance);
            matrices.capacitance.add_branch(i, j, coupling.capacitance);
        }
        let end = |end: usize| {
            let conductors = lines.iter().map(move |line| line.nodes[2 * end]);
            conductors.chain([lines[0].nodes[2 * end + 1]])
        };
        Some(LineInstance {
            name: first.name.clone(),
            nodes: end(0).chain(end(1)).collect(),
            law: LineLaw::Coupled(Arc::new(matrices.card(&first.name))),
            length: lines[0].length,
            start: None,
            copies: lines[0].copies,
        })
    }
}

/// Lines that are coupled directly or through others, as lists of their numbers.
fn systems_of(couplings: &[([usize; 2], &LineCoupling)]) -> Vec<Vec<usize>> {
    let mut systems: Vec<Vec<usize>> = Vec::new();
    for (pair, _) in couplings {
        let touches = |system: &Vec<usize>| pair.iter().any(|line| system.contains(line));
        let (joined, others): (Vec<_>, Vec<_>) = systems.into_iter().partition(touches);
        let mut system: Vec<usize> = joined.into_iter().flatten().chain(*pair).collect();
        system.sort_unstable();
        system.dedup();
        systems = others;
        systems.push(system);
    }
    systems
}

/// Why lines cannot be coupled.
fn misfit(lines: &[&LineInstance]) -> Option<&'static str> {
    let first = lines[0];
    if lines.len() > MOST_LINES {
        return Some("more than 10 lines are coupled to each other");
    }
    if lines.iter().any(|line| line.length != first.length) {
        return Some("lines that are coupled must have the same `len`");
    }
    if lines.iter().any(|line| [1, 3].iter().any(|&end| line.nodes[end] != first.nodes[end])) {
        return Some(
            "lines that are coupled must share the node through which their currents return, at \
             each end",
        );
    }
    let has_start = lines.iter().any(|line| line.start.is_some());
    has_start.then_some("`ic` of a line that is coupled is not supported")
}
