//! Models from the files that a netlist names with `.hdl`.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::{Diagnostic, SimResult, Span};
use ohmic_device::outside::{Allowance, ModelLibrary};
use ohmic_device::{BuildWarning, DeviceBatch, ElementKind, ElementSpec, Layout, Options};

use crate::code;
use crate::model::is_built_in;
use crate::numerical::is_numerical;
use crate::report::Reports;

/// A file with models, which are ready to use.
#[derive(Clone)]
pub(crate) struct ModelFile {
    pub(crate) path: PathBuf,
    /// The macros that the netlist defines for it.
    pub(crate) defines: Vec<(String, String)>,
    pub(crate) library: Arc<dyn ModelLibrary>,
    /// Where the netlist names it.
    pub(crate) span: Span,
}

impl fmt::Debug for ModelFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ModelFile").field(&self.path).finish()
    }
}

impl ModelFile {
    /// Whether it is this file, read in the same way.
    pub(crate) fn is(&self, path: &Path, defines: &[(String, String)]) -> bool {
        self.path == path && self.defines == defines
    }
}

/// The models of all files.
#[derive(Clone, Default)]
pub(crate) struct OutsideModels {
    libraries: Vec<Arc<dyn ModelLibrary>>,
    /// The analog halves of mixed modules, which no netlist can name.
    halves: Vec<Arc<dyn ModelLibrary>>,
}

impl OutsideModels {
    /// Puts the files together. Names that collide are reported at the statement.
    pub(crate) fn new(files: &[ModelFile], reports: &mut Reports) -> Self {
        let mut models = Self::default();
        for file in files {
            if let Err(error) = models.add(file, reports) {
                // Its models would only be reported as missing.
                reports.ignore_missing_names = true;
                reports.push(error);
            }
        }
        models
    }

    fn add(&mut self, file: &ModelFile, reports: &mut Reports) -> Result<(), Diagnostic> {
        let shown = file.path.display();
        let kinds = file.library.kinds();
        for (index, kind) in kinds.iter().enumerate() {
            let problem = if self.has(kind) {
                format!("`{shown}` has the model `{kind}`, as another file does")
            } else if kinds[..index].contains(kind) {
                format!("`{shown}` has two models `{kind}`, but netlists ignore upper case")
            } else if is_built_in(kind) {
                let message =
                    format!("the model `{kind}` of `{shown}` is hidden by the built-in one");
                reports.push(Diagnostic::warning(code::HIDDEN_MODEL, message, file.span));
                continue;
            } else {
                continue;
            };
            return Err(Diagnostic::error(code::OUTSIDE_LIBRARY, problem, file.span));
        }
        self.libraries.push(Arc::clone(&file.library));
        Ok(())
    }

    /// Adds the analog half of a mixed module, and returns the type of its model.
    pub(crate) fn add_half(&mut self, half: Arc<dyn ModelLibrary>) -> String {
        let kind = half.kinds().into_iter().next().unwrap_or_default();
        if !self.halves.iter().any(|known| known.kinds().contains(&kind)) {
            self.halves.push(half);
        }
        kind
    }

    /// Whether some file has models of this type.
    pub(crate) fn has(&self, kind: &str) -> bool {
        self.kinds().iter().any(|known| known == kind)
    }

    /// Whether a netlist has nodes to connect to an element of this type.
    pub(crate) fn has_terminals(&self, kind: &str) -> bool {
        self.libraries.iter().all(|library| library.has_terminals(kind))
    }

    /// The types of all files that no built-in type hides.
    pub(crate) fn kinds(&self) -> Vec<String> {
        let kinds = self.libraries.iter().flat_map(|library| library.kinds());
        kinds.filter(|kind| !is_built_in(kind)).collect()
    }

    /// Builds every element, with a built-in model or one from a file. Those with a
    /// [numerical](crate::numerical) one are left out.
    pub(crate) fn build(
        &self,
        elements: &[ElementSpec],
        options: &Options,
        layout: &mut dyn Layout,
        allowance: &mut Allowance,
        warnings: &mut Vec<BuildWarning>,
    ) -> SimResult<Vec<Box<dyn DeviceBatch>>> {
        let is_outside = |spec: &ElementSpec| matches!(spec.kind, ElementKind::Outside);
        let is_bsim = |spec: &ElementSpec| {
            matches!(spec.kind, ElementKind::Mosfet)
                && spec.model.as_ref().is_some_and(|card| ohmic_bsim::is_bsim(card))
        };
        let is_hicum = |spec: &ElementSpec| {
            matches!(spec.kind, ElementKind::Bjt)
                && spec.model.as_ref().is_some_and(|card| ohmic_hicum::is_hicum(card))
        };
        let is_hisim = |spec: &ElementSpec| {
            matches!(spec.kind, ElementKind::Mosfet)
                && spec.model.as_ref().is_some_and(|card| ohmic_hisim::is_hisim(card))
        };
        let is_special = |spec: &ElementSpec| {
            is_outside(spec)
                || is_bsim(spec)
                || is_hisim(spec)
                || is_hicum(spec)
                || is_numerical(spec)
        };
        if !elements.iter().any(is_special) {
            return ohmic_models::build(elements, options, layout, warnings);
        }
        let known = elements.iter().filter(|spec| !is_numerical(spec)).cloned();
        let (outside, rest): (Vec<_>, Vec<_>) = known.partition(is_outside);
        let (bsim, rest): (Vec<_>, Vec<_>) = rest.into_iter().partition(is_bsim);
        let (hisim, rest): (Vec<_>, Vec<_>) = rest.into_iter().partition(is_hisim);
        let (hicum, built_in): (Vec<_>, Vec<_>) = rest.into_iter().partition(is_hicum);
        let mut batches = ohmic_models::build(&built_in, options, layout, warnings)?;
        batches.extend(ohmic_bsim::build(&bsim, options, layout, warnings)?);
        batches.extend(ohmic_hisim::build(&hisim, options, layout, warnings)?);
        batches.extend(ohmic_hicum::build(&hicum, options, layout, allowance, warnings)?);
        for library in self.libraries.iter().chain(&self.halves) {
            let kinds = library.kinds();
            let own = |spec: &&ElementSpec| {
                spec.model.as_ref().is_some_and(|card| kinds.contains(&card.kind))
            };
            let elements: Vec<ElementSpec> = outside.iter().filter(own).cloned().collect();
            batches.extend(library.build(&elements, options, layout, allowance)?);
            warnings.extend(library.remarks(&elements));
        }
        Ok(batches)
    }
}
