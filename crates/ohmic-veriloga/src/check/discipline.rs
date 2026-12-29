//! Natures and disciplines.

use std::collections::HashMap;

use crate::form;
use crate::names::{Name, Names, keyword};
use crate::problem::{Checked, Problem, code, warn};
use crate::token::Sign;
use crate::tree::{Discipline, Nature, NodeId, NodeKind, Tree, Word};

/// A discipline of the file.
#[derive(Debug)]
pub(super) struct Entry {
    pub(super) discipline: form::Discipline,
    pub(super) is_discrete: bool,
}

/// The disciplines of the file by their names.
#[derive(Debug, Default)]
pub(super) struct Disciplines {
    pub(super) entries: HashMap<Name, Entry>,
    pub(super) natures: HashMap<Name, form::Nature>,
}

impl Disciplines {
    pub(super) fn read(tree: &Tree, names: &Names, problems: &mut Vec<Problem>) -> Self {
        let mut all = Self::default();
        for nature in &tree.natures {
            if let Err(problem) = all.add_nature(nature, tree, names, problems) {
                problems.push(*problem);
            }
        }
        for nature in &tree.natures {
            for (entry, value) in &nature.entries {
                let is_reference = matches!(entry.name, keyword::DDT_NATURE | keyword::IDT_NATURE);
                if is_reference && let Err(problem) = all.referred(*value, tree, names) {
                    problems.push(*problem);
                }
            }
        }
        for discipline in &tree.disciplines {
            if let Err(problem) = all.add_discipline(discipline, names) {
                problems.push(*problem);
            }
        }
        all
    }

    fn referred(&self, value: NodeId, tree: &Tree, names: &Names) -> Checked<&form::Nature> {
        let node = tree.node(value);
        let NodeKind::Name(name) = node.kind else {
            return Err(Problem::error(code::SYNTAX, node.place, "expected a nature").into());
        };
        self.nature(Word { name, place: node.place }, names)
    }

    fn nature(&self, word: Word, names: &Names) -> Checked<&form::Nature> {
        self.natures.get(&word.name).ok_or_else(|| {
            let message = format!("there is no nature `{}`", names.text(word.name));
            Problem::error(code::UNKNOWN_NAME, word.place, message).into()
        })
    }

    fn add_nature(
        &mut self,
        nature: &Nature,
        tree: &Tree,
        names: &Names,
        problems: &mut Vec<Problem>,
    ) -> Checked<()> {
        let name = names.text(nature.name.name).to_owned();
        let mut made = match nature.base {
            Some(base) => self.nature(base, names)?.clone(),
            None => form::Nature {
                name: String::new(),
                access: String::new(),
                units: String::new(),
                abstol: 0.0,
            },
        };
        made.name.clone_from(&name);
        for (entry, value) in &nature.entries {
            let node = tree.node(*value);
            match (entry.name, &node.kind) {
                (keyword::ACCESS, NodeKind::Name(access)) => {
                    names.text(*access).clone_into(&mut made.access);
                }
                (keyword::UNITS, NodeKind::Text(units)) => {
                    names.text(*units).clone_into(&mut made.units);
                }
                (keyword::ABSTOL, _) => {
                    let found = constant(tree, *value).filter(|abstol| *abstol > 0.0);
                    made.abstol = found.ok_or_else(|| {
                        let message = "`abstol` must be a positive number";
                        Problem::error(code::BAD_CONSTANT, node.place, message)
                    })?;
                }
                (keyword::DDT_NATURE | keyword::IDT_NATURE, _) => {}
                (keyword::ACCESS | keyword::UNITS, _) => {
                    let message = "`access` needs a name, and `units` a text";
                    return Err(Problem::error(code::WRONG_TYPE, node.place, message).into());
                }
                (other, _) => {
                    let message = format!("`{}` has no effect in a nature", names.text(other));
                    warn(problems, Problem::warning(code::NO_EFFECT, entry.place, message));
                }
            }
        }
        if made.access.is_empty() || made.abstol == 0.0 {
            let message = format!("the nature `{name}` needs `access` and `abstol`");
            return Err(Problem::error(code::BAD_DISCIPLINE, nature.name.place, message).into());
        }
        if self.natures.insert(nature.name.name, made).is_some() {
            return Err(taken(nature.name, names));
        }
        Ok(())
    }

    fn add_discipline(&mut self, discipline: &Discipline, names: &Names) -> Checked<()> {
        let find = |word: Option<Word>| -> Checked<Option<form::Nature>> {
            word.map(|word| self.nature(word, names).cloned()).transpose()
        };
        let made = form::Discipline {
            name: names.text(discipline.name.name).to_owned(),
            potential: find(discipline.potential)?,
            flow: find(discipline.flow)?,
        };
        let entry = Entry { discipline: made, is_discrete: discipline.is_discrete };
        if self.entries.insert(discipline.name.name, entry).is_some() {
            return Err(taken(discipline.name, names));
        }
        Ok(())
    }

    /// Whether a function reads the quantity of some discipline.
    pub(super) fn is_access(&self, function: &str) -> bool {
        matches!(function, "potential" | "flow")
            || self.natures.values().any(|nature| nature.access == function)
    }
}

/// An error about a name that is declared again.
pub(crate) fn taken(word: Word, names: &Names) -> Box<Problem> {
    let message = format!("`{}` is declared twice", names.text(word.name));
    Problem::error(code::NAME_TAKEN, word.place, message).into()
}

/// The value of an expression that has only numbers in it.
fn constant(tree: &Tree, id: NodeId) -> Option<f64> {
    Some(match tree.node(id).kind {
        NodeKind::Real(value) => value,
        NodeKind::Integer(value) => f64::from(value),
        NodeKind::Unary(Sign::Minus, value) => -constant(tree, value)?,
        NodeKind::Binary(Sign::Star, left, right) => constant(tree, left)? * constant(tree, right)?,
        NodeKind::Binary(Sign::Slash, left, right) => {
            constant(tree, left)? / constant(tree, right)?
        }
        _ => return None,
    })
}
