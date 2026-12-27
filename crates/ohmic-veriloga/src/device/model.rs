//! A module with the programs that were made for it.

use std::sync::{Arc, Mutex, PoisonError};

use ohmic_device::{ModelCard, Options, ParamSet, ParamValue};
use ohmic_models::kit::CELSIUS;

use super::Variant;
use super::names::{Named, Names, assign, rounding};
use crate::environment::FIXED;
use crate::form::{Library, Module, NodeId};
use crate::problem::{Problem, code};
use crate::settings::Given;
use crate::trace::Subject;

/// A module of a compiled file.
///
/// Circuits are built again and again in sweeps, so the programs stay here.
#[derive(Debug)]
pub(crate) struct Model {
    library: Arc<Library>,
    index: usize,
    /// See [`Limits::values`](crate::Limits::values).
    pub(super) largest: usize,
    pub(super) names: Names,
    /// Names of the internal nodes in lower case, each only once.
    nodes: Vec<String>,
    variants: Mutex<Vec<Arc<Variant>>>,
}

impl Model {
    pub(crate) fn new(library: Arc<Library>, index: usize, largest: usize) -> Self {
        let module = &library.modules[index];
        let names = Names::new(module);
        let mut nodes: Vec<String> = Vec::new();
        for node in &module.nodes {
            let plain = node.name.to_lowercase();
            let mut name = plain.clone();
            let mut count = 1;
            while nodes.contains(&name) {
                count += 1;
                name = format!("{plain}_{count}");
            }
            nodes.push(name);
        }
        Self { index, largest, names, nodes, variants: Mutex::default(), library }
    }

    pub(crate) fn module(&self) -> &Module {
        &self.library.modules[self.index]
    }

    pub(super) fn node_name(&self, node: NodeId) -> &str {
        &self.nodes[node.index()]
    }

    /// Reads a model card.
    pub(super) fn card(&self, card: &ModelCard) -> Result<Card, String> {
        let mut found =
            Card { given: Given::new(self.module()), multiplier: 1.0, names: Vec::new() };
        for (name, value) in card.params.iter() {
            match self.names.find(name)? {
                Some(Named::Parameter(id)) => {
                    assign(&mut found.given, self.module(), id, name, value)?;
                    found.names.push((name.to_owned(), value.clone()));
                }
                Some(Named::Multiplier) => found.multiplier = multiplier(name, value)?,
                Some(Named::Output(_)) => {
                    return Err(format!("`{name}` is a result and cannot be set"));
                }
                None => {
                    let module = &self.module().name;
                    return Err(format!("`{module}` has no parameter `{name}`"));
                }
            }
        }
        Ok(found)
    }

    /// Tells about values that are rounded.
    pub(super) fn roundings(&self, params: &ParamSet) -> Vec<(String, String)> {
        let rounded = |(name, value): (&str, &ParamValue)| {
            let Ok(Some(Named::Parameter(id))) = self.names.find(name) else { return None };
            let parameter = &self.module().parameters[id.index()];
            Some((name.to_owned(), rounding(parameter, name, value)?))
        };
        params.iter().filter_map(rounded).collect()
    }

    /// The programs for a device, and its table of fixed numbers. New programs take the
    /// values that they need from the allowed ones in `subject`.
    pub(super) fn variant(
        &self,
        subject: &mut Subject,
    ) -> Result<(Arc<Variant>, Vec<f64>), String> {
        let lock = || self.variants.lock().unwrap_or_else(PoisonError::into_inner);
        let find = |variants: &[Arc<Variant>]| {
            variants.iter().rev().find_map(|one| Some((Arc::clone(one), one.table(subject)?)))
        };
        let known = lock().clone();
        let (variant, table) = match find(&known) {
            Some(found) => found,
            None => {
                let made = Arc::new(self.make(subject)?);
                let table = made.table(subject).ok_or("its programs do not fit")?;
                self.keep(&made, &mut lock());
                (made, table)
            }
        };
        if let Some(id) = variant.refused(&table) {
            let parameter = &self.module().parameters[id.index()];
            let place = self.library.sources.describe(parameter.place.span);
            return Err(format!("`{}` is out of its range ({place})", parameter.name));
        }
        Ok((variant, table))
    }

    /// Makes new programs, and takes what that costs from the allowed values.
    fn make(&self, subject: &mut Subject) -> Result<Variant, String> {
        Variant::new(self.module(), subject)
            .inspect(|made| subject.largest = subject.largest.saturating_sub(made.work))
            .map_err(|problem| {
                let mut message = self.describe(&problem);
                if problem.code == code::TOO_LARGE {
                    if subject.largest < self.largest {
                        message.push_str("; the devices before it count too");
                    }
                    subject.largest = 0;
                }
                message
            })
    }

    /// Keeps programs for the next circuit. There is room for as many as one circuit may
    /// have, and the oldest ones go first.
    fn keep(&self, made: &Arc<Variant>, variants: &mut Vec<Arc<Variant>>) {
        variants.push(Arc::clone(made));
        let mut work: usize = variants.iter().map(|one| one.work).sum();
        while work > self.largest && variants.len() > 1 {
            work -= variants.remove(0).work;
        }
    }

    /// A problem in one line, with its place.
    fn describe(&self, problem: &Problem) -> String {
        let place = self.library.sources.describe(problem.place.span);
        format!("{} ({place})", problem.message)
    }
}

/// The parameters in a `.model` statement.
#[derive(Clone, Debug)]
pub(super) struct Card {
    pub(super) given: Given,
    pub(super) multiplier: f64,
    /// The same as they were written.
    pub(super) names: Vec<(String, ParamValue)>,
}

/// Reads a number of parallel devices.
pub(super) fn multiplier(name: &str, value: &ParamValue) -> Result<f64, String> {
    match value {
        ParamValue::Number(value) if *value > 0.0 && value.is_finite() => Ok(*value),
        ParamValue::Number(_) => Err(format!("`{name}` must be greater than zero")),
        _ => Err(format!("`{name}` needs a number")),
    }
}

/// The numbers that are fixed for a device besides parameters.
pub(super) fn fixed_numbers(options: &Options, kelvin: f64, multiplier: f64) -> [f64; FIXED] {
    [
        kelvin,
        multiplier,
        options.nominal_temperature - CELSIUS,
        options.reltol,
        options.vntol,
        options.abstol,
    ]
}
