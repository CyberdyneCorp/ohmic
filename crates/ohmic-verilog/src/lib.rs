//! Digital Verilog, IEEE 1364-2005, the language of SystemVerilog for designs and test benches,
//! IEEE 1800-2017, and modules of Verilog-AMS, for a netlist.
//!
//! [`Library::parse`] reads a file, [`Library::build`] writes one module out with everything inside
//! it, and a [`Machine`] runs that. `DESIGN.md` beside this crate has the reasons for its design.

mod bits;
mod design;
mod elaborate;
mod limits;
mod machine;
mod number;
mod objects;
mod open;
mod operate;
mod parse;
mod pooled;
mod primitive;
mod problem;
mod rule;
mod sequence;
mod strength;
mod tree;
pub mod wiring;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_veriloga::{Failure, Problem, code, text};

pub use bits::Bit;
pub use design::{Design, End, Heard, Joint, Pin, Told};
pub use limits::Limits;
pub use machine::{FileText, Input, Machine, Notice, Output};
pub use ohmic_veriloga::{Options, SourceFiles, Sources};
pub use tree::Strength;

use bits::Bits;
use elaborate::{Surroundings, Value, elaborate};
use parse::Tongue;
use tree::{Declaration, File, Form};

/// The modules of a file.
#[derive(Clone, Debug)]
pub struct Library {
    name: String,
    file: Arc<File>,
    /// Whether each discipline is continuous.
    disciplines: HashMap<Arc<str>, bool>,
    tongue: Tongue,
    limits: ohmic_veriloga::Limits,
    /// The texts that problems refer to.
    pub sources: Sources,
    /// What the preprocessor warns about.
    pub warnings: Vec<Problem>,
}

impl Library {
    /// Reads the text of a file. `name` is what messages call it, and what `files` gets to find the
    /// files that it includes.
    pub fn parse(
        name: &str,
        text: &str,
        files: &dyn SourceFiles,
        options: &Options,
    ) -> Result<Self, Box<Failure>> {
        let read = text::read(name, text, files, options)?;
        Self::from_text(name, read, Tongue::Verilog, options)
    }

    /// Reads a file with SystemVerilog, IEEE 1800-2017.
    pub fn parse_system(
        name: &str,
        text: &str,
        files: &dyn SourceFiles,
        options: &Options,
    ) -> Result<Self, Box<Failure>> {
        let read = text::read_system(name, text, files, options)?;
        Self::from_text(name, read, Tongue::System, options)
    }

    /// Reads a file with Verilog-AMS, if it has more than modules of Verilog-A.
    pub fn parse_mixed(
        name: &str,
        text: &str,
        files: &dyn SourceFiles,
        options: &Options,
    ) -> Result<Option<Self>, Box<Failure>> {
        let read = text::read_mixed(name, text, files, options)?;
        if !parse::is_mixed(&read.tokens) {
            return Ok(None);
        }
        Self::from_text(name, read, Tongue::Mixed, options).map(Some)
    }

    fn from_text(
        name: &str,
        read: text::Text,
        tongue: Tongue,
        options: &Options,
    ) -> Result<Self, Box<Failure>> {
        let text::Text { tokens, sources, mut warnings } = read;
        let file = parse::parse(tokens, tongue).and_then(|(file, disciplines)| {
            let modules = file.modules.iter().filter(|module| module.form != Form::Unit);
            let primitives = file.primitives.iter().map(|primitive| &primitive.name);
            let mut names = HashSet::new();
            for name in modules.map(|module| &module.name).chain(primitives) {
                if !names.insert(&name.text) {
                    let message = format!("the module `{}` is declared twice", name.text);
                    return Err(Problem::error(code::NAME_TAKEN, name.place, message).into());
                }
            }
            Ok((file, disciplines))
        });
        match file {
            Ok((mut file, disciplines)) => {
                warnings.append(&mut file.warnings);
                let (name, file, limits) = (name.to_owned(), Arc::new(file), options.limits);
                Ok(Self { name, file, disciplines, tongue, limits, sources, warnings })
            }
            Err(problem) => {
                let problems = warnings.into_iter().chain([*problem]).collect();
                Err(Box::new(Failure { problems, sources }))
            }
        }
    }

    /// The names of the modules, in the order of the file.
    pub fn modules(&self) -> impl Iterator<Item = &str> {
        let is_placed = |module: &&tree::Module| !module.connects && module.form == Form::Module;
        let modules = self.file.modules.iter().filter(is_placed);
        modules.map(|module| &*module.name.text)
    }

    /// The parameters of a module that a netlist can set.
    pub fn parameters(&self, module: &str) -> impl Iterator<Item = &str> {
        let module = self.file.modules.iter().find(|known| *known.name.text == *module);
        let items = module.map_or(&[][..], |module| &module.items);
        elaborate::declarations(items)
            .filter_map(|declaration| match declaration {
                Declaration::Parameters { is_local: false, values, .. } => Some(values),
                _ => None,
            })
            .flatten()
            .map(|preset| &*preset.name.text)
    }

    /// Writes out a module with values for its parameters. A parameter is found whatever the case of
    /// its letters, as names in a netlist have none. With the design come warnings; without one,
    /// errors as well.
    pub fn build(
        &self,
        module: &str,
        parameters: &[(String, f64)],
        files: &dyn SourceFiles,
        limits: Limits,
        cancel: &CancelToken,
    ) -> Result<(Design, Vec<Problem>), Vec<Problem>> {
        let modules = &self.file.modules;
        let Some(index) = modules.iter().position(|known| *known.name.text == *module) else {
            let message = format!("there is no module `{module}`");
            let place = ohmic_veriloga::Place::START;
            return Err(vec![Problem::error(code::UNKNOWN_NAME, place, message)]);
        };
        let around = Surroundings {
            modules,
            primitives: &self.file.primitives,
            is_mixed: self.tongue == Tongue::Mixed,
            is_system: self.tongue == Tongue::System,
            disciplines: &self.file.kinds,
            kinds: &self.disciplines,
            has_rules: self.file.has_rules,
            connects: &self.file.connects,
            resolves: &self.file.resolves,
            sources: &self.sources,
            models: &self.limits,
            name: &self.name,
            files,
            limits,
            cancel,
        };
        let values = parameters.iter().map(|(name, value)| (name.clone(), parameter(*value)));
        elaborate(&around, index, values.collect())
    }
}

/// A number of a netlist as a parameter: an integer if it is whole.
fn parameter(value: f64) -> Value {
    if value.fract() != 0.0 || value.abs() >= 2_f64.powi(63) {
        return Value::Real(value);
    }
    let is_small = (-2_f64.powi(31)..2_f64.powi(31)).contains(&value);
    Value::Bits(Bits::from_f64(if is_small { 32 } else { 64 }, value), true)
}
