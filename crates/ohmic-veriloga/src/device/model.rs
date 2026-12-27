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

/// The most variants that are kept, as each device looks through them. All together they
/// are also no larger than those of one circuit may be.
const VARIANTS: usize = 64;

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

    /// Keeps programs for the next circuit, if there is room.
    fn keep(&self, made: &Arc<Variant>, variants: &mut Vec<Arc<Variant>>) {
        let work: usize = variants.iter().map(|one| one.work).sum();
        if variants.len() < VARIANTS && work + made.work <= self.largest {
            variants.push(Arc::clone(made));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program::Registers;
    use crate::{NoFiles, compile};

    /// A module `m` with the integer parameter `k`.
    fn model(declarations: &str, body: &str, largest: usize) -> Model {
        let text = format!(
            "`include \"disciplines.vams\"\nmodule m(p, n);\ninout p, n;\nelectrical p, n;\n\
             parameter integer k = 1;\n{declarations}\nanalog begin\n{body}\nend\nendmodule\n"
        );
        let library = compile("m.va", &text, &NoFiles, &crate::Options::default()).unwrap();
        Model::new(Arc::new(library), 0, largest)
    }

    fn variant(model: &Model, k: u32) -> (Arc<Variant>, Vec<f64>) {
        let mut params = ParamSet::default();
        params.set("k", ParamValue::Number(f64::from(k)));
        let card = ModelCard { name: "c".into(), kind: "m".into(), params, bin: None };
        let given = model.card(&card).unwrap().given;
        let fixed = fixed_numbers(&Options::default(), 300.0, 1.0);
        model.variant(&mut given.subject(fixed, 2, 1_000_000)).unwrap()
    }

    /// What stays from devices with loops of 1 to `count` passes.
    fn kept(largest: usize, count: u32) -> (usize, usize) {
        let body = "x = 0; repeat (k) x = x + sin(V(p, n) + x); I(p, n) <+ x;";
        let model = model("real x;", body, largest);
        (1..=count).for_each(|passes| drop(variant(&model, passes)));
        let variants = model.variants.lock().unwrap();
        (variants.len(), variants.iter().map(|one| one.work).sum())
    }

    #[test]
    fn the_work_of_a_loop_is_that_of_its_calculations() {
        // With this many variables, 4000 passes of the loop are allowed for the first only.
        for (count, is_allowed) in [(1, true), (2000, false)] {
            let each = |write: &dyn Fn(usize) -> String| (0..count).map(write).collect::<String>();
            let declarations = format!("real x{};", each(&|at| format!(", z{at}")));
            let body = format!(
                "x = 0; while (x < 4000 * V(p, n)) begin x = x + 1; {} end {}",
                each(&|at| format!("z{at} = z{at} + V(p, n) * {at}.5; ")),
                each(&|at| format!("I(p, n) <+ z{at}; ")),
            );
            let (variant, table) = variant(&model(&declarations, &body, usize::MAX), 1);
            let fixed: Vec<[f64; 1]> = table.iter().map(|value| [*value]).collect();
            let mut registers = Registers::<1>::default();
            registers.inputs(&variant.main).fill([1.0]);
            assert_eq!(variant.main.run(&mut registers, &fixed, true), is_allowed, "{count}");
        }
    }

    #[test]
    fn a_model_keeps_no_more_programs_than_one_circuit_may_have() {
        let (count, work) = kept(5_000, 40);
        assert!((2..40).contains(&count) && work <= 5_000, "{count} with {work}");
        assert_eq!(kept(usize::MAX, 70).0, VARIANTS);
    }
}
