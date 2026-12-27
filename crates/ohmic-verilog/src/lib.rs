//! Digital Verilog, IEEE 1364-2005, for modules in a netlist.
//!
//! [`Library::parse`] reads a file, [`Library::build`] writes one module out with everything inside
//! it, and a [`Machine`] runs that. `DESIGN.md` beside this crate has the reasons for its design.

mod bits;
mod design;
mod elaborate;
mod limits;
mod machine;
mod number;
mod operate;
mod parse;
mod problem;
mod strength;
mod tree;

use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_veriloga::{Failure, Problem, code, text};

pub use bits::Bit;
pub use design::{Design, Heard, Pin, Told};
pub use limits::Limits;
pub use machine::{Input, Machine, Notice, Output};
pub use ohmic_veriloga::{Options, SourceFiles, Sources};
pub use tree::Strength;

use bits::Bits;
use elaborate::{Surroundings, Value, elaborate};
use tree::{Declaration, Module};

/// The modules of a file.
#[derive(Clone, Debug)]
pub struct Library {
    name: String,
    modules: Arc<[Module]>,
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
        let text::Text { tokens, sources, warnings } = text::read(name, text, files, options)?;
        let modules = parse::parse(tokens).and_then(|modules| {
            for (index, module) in modules.iter().enumerate() {
                if modules[..index].iter().any(|other| other.name.text == module.name.text) {
                    let message = format!("the module `{}` is declared twice", module.name.text);
                    let place = module.name.place;
                    return Err(Problem::error(code::NAME_TAKEN, place, message).into());
                }
            }
            Ok(modules)
        });
        match modules {
            Ok(modules) => {
                Ok(Self { name: name.to_owned(), modules: modules.into(), sources, warnings })
            }
            Err(problem) => {
                let problems = warnings.into_iter().chain([*problem]).collect();
                Err(Box::new(Failure { problems, sources }))
            }
        }
    }

    /// The names of the modules, in the order of the file.
    pub fn modules(&self) -> impl Iterator<Item = &str> {
        self.modules.iter().map(|module| &*module.name.text)
    }

    /// The parameters of a module that a netlist can set.
    pub fn parameters(&self, module: &str) -> impl Iterator<Item = &str> {
        let module = self.modules.iter().find(|known| *known.name.text == *module);
        let items = module.map_or(&[][..], |module| &module.items);
        elaborate::declarations(items)
            .filter_map(|declaration| match declaration {
                Declaration::Parameters { is_local: false, values, .. } => Some(values),
                _ => None,
            })
            .flatten()
            .map(|(word, _)| &*word.text)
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
        let Some(index) = self.modules().position(|name| name == module) else {
            let message = format!("there is no module `{module}`");
            let place = ohmic_veriloga::Place::START;
            return Err(vec![Problem::error(code::UNKNOWN_NAME, place, message)]);
        };
        let around =
            Surroundings { modules: &self.modules, name: &self.name, files, limits, cancel };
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
