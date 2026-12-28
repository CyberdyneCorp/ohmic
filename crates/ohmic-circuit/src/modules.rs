//! The modules of digital Verilog and Verilog-AMS from the files that a netlist names with `.hdl`.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::{Diagnostic, Severity};
use ohmic_verilog::{Design, Library, Sources};

use crate::context::LoadContext;
use crate::verilog::{DataFiles, diagnostics, move_after};

/// Designs with errors before loading ends, as each can take as long as the largest one.
const MOST_FAILURES: usize = 20;

/// A file with modules.
#[derive(Clone, Debug)]
pub(crate) struct ModuleFile {
    pub(crate) path: PathBuf,
    /// The macros that the netlist defines for it.
    pub(crate) defines: Vec<(String, String)>,
    pub(crate) library: Arc<Library>,
    /// The number of its first text among the sources of the netlist.
    pub(crate) first: usize,
}

impl ModuleFile {
    /// Whether it is this file, read in the same way.
    pub(crate) fn is(&self, path: &Path, defines: &[(String, String)]) -> bool {
        self.path == path && self.defines == defines
    }
}

fn has_extension(name: &str, wanted: &str) -> bool {
    Path::new(name).extension().is_some_and(|extension| extension.eq_ignore_ascii_case(wanted))
}

/// Whether the name of a file says that it has digital Verilog or SystemVerilog.
pub(crate) fn is_digital(name: &str) -> bool {
    has_extension(name, "v") || is_system(name)
}

/// Whether the name of a file says that it has SystemVerilog.
pub(crate) fn is_system(name: &str) -> bool {
    has_extension(name, "sv")
}

/// Whether a file may have modules with digital parts beside the analog ones.
pub(crate) fn is_mixed(name: &str) -> bool {
    has_extension(name, "vams")
}

/// A module: its file, and its name as it is written there.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ModuleId {
    file: usize,
    pub(crate) name: String,
}

/// A module with values for its parameters, by their bits.
type Key = (ModuleId, Vec<(String, u64)>);

/// The modules of all files, and those that elements use.
#[derive(Default)]
pub(crate) struct Modules {
    files: Vec<ModuleFile>,
    /// What was written out before. `None` had errors.
    designs: HashMap<Key, Option<Arc<Design>>>,
    failures: usize,
    /// The statements of all designs, and the bits of all instances.
    parts: usize,
    bits: usize,
    /// Bytes that may still be read by `$readmemh`.
    bytes: Cell<usize>,
}

impl Modules {
    pub(crate) fn new(files: &[ModuleFile], context: &LoadContext) -> Self {
        let bytes = Cell::new(context.limits.repeated_bytes);
        Self { files: files.to_vec(), bytes, ..Self::default() }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The names of all modules, as a netlist sees them.
    pub(crate) fn names(&self) -> impl Iterator<Item = String> {
        let names = self.files.iter().flat_map(|file| file.library.modules());
        names.map(str::to_ascii_lowercase)
    }

    /// The modules that a netlist can mean by `name`, where upper case does not count.
    pub(crate) fn find(&self, name: &str) -> Vec<ModuleId> {
        let files = self.files.iter().enumerate();
        let all = files.flat_map(|(file, known)| {
            known.library.modules().map(move |name| ModuleId { file, name: name.to_owned() })
        });
        all.filter(|module| module.name.eq_ignore_ascii_case(name)).collect()
    }

    /// How many parameters of the module a netlist can mean by `name`.
    pub(crate) fn count_parameters(&self, module: &ModuleId, name: &str) -> usize {
        let parameters = self.files[module.file].library.parameters(&module.name);
        parameters.filter(|known| known.eq_ignore_ascii_case(name)).count()
    }

    /// The parameters that a netlist can set.
    pub(crate) fn parameters(&self, module: &ModuleId) -> Vec<&str> {
        self.files[module.file].library.parameters(&module.name).collect()
    }

    pub(crate) fn sources(&self, module: &ModuleId) -> Arc<Sources> {
        Arc::new(self.files[module.file].library.sources.clone())
    }

    /// Writes out a module, unless there was one with the same parameters. The messages
    /// about it are new only then. The error says that all of them are too large
    /// together, or wrong too often.
    pub(crate) fn design(
        &mut self,
        module: &ModuleId,
        mut parameters: Vec<(String, f64)>,
        context: &LoadContext,
    ) -> Result<(Option<Arc<Design>>, Vec<Diagnostic>), String> {
        parameters.sort_by(|a, b| a.0.cmp(&b.0));
        let bits = parameters.iter().map(|(name, value)| (name.clone(), value.to_bits()));
        let key = (module.clone(), bits.collect());
        let limits = context.limits.modules;
        let mut messages = Vec::new();
        let design = if let Some(known) = self.designs.get(&key) {
            known.clone()
        } else {
            let file = &self.files[module.file];
            let data = DataFiles::new(&*context.files, &self.bytes);
            let cancel = &context.cancel;
            let built = file.library.build(&module.name, &parameters, &data, limits, cancel);
            let (design, problems) = match built {
                Ok((design, problems)) => (Some(Arc::new(design)), problems),
                Err(problems) => (None, problems),
            };
            messages = diagnostics(&problems, &file.library.sources);
            debug_assert!(design.is_some() || messages.iter().any(is_error));
            move_after(&mut messages, file.first);
            self.parts += design.as_ref().map_or(0, |design| design.parts());
            self.failures += usize::from(design.is_none());
            self.designs.insert(key, design.clone());
            design
        };
        self.bits = self.bits.saturating_add(design.as_ref().map_or(0, |design| design.bits()));
        if self.failures >= MOST_FAILURES {
            return Err("too many Verilog modules have errors, so the others are not read".into());
        }
        if self.bits > limits.bits || self.parts > limits.parts {
            return Err(format!(
                "the Verilog modules of the netlist are too large together: they may have {} bits \
                 and {} statements, operators and instances",
                limits.bits, limits.parts
            ));
        }
        Ok((design, messages))
    }
}

fn is_error(diagnostic: &Diagnostic) -> bool {
    diagnostic.severity == Severity::Error
}
