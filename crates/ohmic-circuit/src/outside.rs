//! Models from files that the netlist names with `.osdi`.

use std::path::PathBuf;
use std::sync::Arc;

use ohmic_base::{Diagnostic, SimResult, Span};
use ohmic_device::outside::{self, ModelLibrary};
use ohmic_device::{BuildWarning, DeviceBatch, ElementKind, ElementSpec, Layout, Options};

use crate::code;
use crate::context::LoadContext;
use crate::model::is_built_in;
use crate::report::Reports;

/// A file that the netlist asks for.
#[derive(Clone, Debug)]
pub(crate) struct Request {
    pub(crate) path: PathBuf,
    pub(crate) span: Span,
}

/// The open files.
#[derive(Clone, Default)]
pub(crate) struct OutsideModels {
    libraries: Vec<Arc<dyn ModelLibrary>>,
}

impl OutsideModels {
    /// Opens every file once. Failures are reported at the statement.
    pub(crate) fn open(requests: &[Request], context: &LoadContext, reports: &mut Reports) -> Self {
        let mut models = Self::default();
        let mut seen: Vec<PathBuf> = Vec::new();
        if let (Some(first), false) = (requests.first(), context.files.allows_compiled_models()) {
            let message = "compiled models are not allowed here";
            reports.ignore_missing_names = true;
            reports.push(Diagnostic::error(code::OUTSIDE_LIBRARY, message, first.span));
            return models;
        }
        for Request { path, span } in requests {
            let identity = path.canonicalize().unwrap_or_else(|_| path.clone());
            if seen.contains(&identity) {
                continue;
            }
            seen.push(identity);
            if let Err(error) = models.add(path, *span, reports) {
                // Its models would only be reported as missing.
                reports.ignore_missing_names = true;
                reports.push(error);
            }
        }
        models
    }

    fn add(
        &mut self,
        path: &std::path::Path,
        span: Span,
        reports: &mut Reports,
    ) -> Result<(), Diagnostic> {
        let shown = path.display();
        let refuse = |message| Diagnostic::error(code::OUTSIDE_LIBRARY, message, span);
        let Some(host) = outside::host() else {
            let message = "this build cannot load compiled Verilog-A models".to_owned();
            return Err(refuse(message).with_help("build it with `--features osdi`"));
        };
        let library =
            host.open(path).map_err(|error| refuse(format!("cannot load `{shown}`: {error}")))?;
        for kind in library.kinds() {
            if self.has(&kind) {
                let message = format!("`{shown}` has the model `{kind}`, as another file does");
                return Err(refuse(message));
            }
            if is_built_in(&kind) {
                let message =
                    format!("the model `{kind}` of `{shown}` is hidden by the built-in one");
                reports.push(Diagnostic::warning(code::HIDDEN_MODEL, message, span));
            }
        }
        self.libraries.push(library);
        Ok(())
    }

    /// Whether some file has models of this type.
    pub(crate) fn has(&self, kind: &str) -> bool {
        self.kinds().iter().any(|known| known == kind)
    }

    /// The types of all files that no built-in type hides.
    pub(crate) fn kinds(&self) -> Vec<String> {
        let kinds = self.libraries.iter().flat_map(|library| library.kinds());
        kinds.filter(|kind| !is_built_in(kind)).collect()
    }

    /// Builds every element, with a built-in model or one from a file.
    pub(crate) fn build(
        &self,
        elements: &[ElementSpec],
        options: &Options,
        layout: &mut dyn Layout,
        warnings: &mut Vec<BuildWarning>,
    ) -> SimResult<Vec<Box<dyn DeviceBatch>>> {
        let is_outside = |spec: &ElementSpec| matches!(spec.kind, ElementKind::Outside);
        let is_bsim = |spec: &ElementSpec| {
            matches!(spec.kind, ElementKind::Mosfet)
                && spec.model.as_ref().is_some_and(|card| ohmic_bsim::is_bsim(card))
        };
        if !elements.iter().any(|spec| is_outside(spec) || is_bsim(spec)) {
            return ohmic_models::build(elements, options, layout, warnings);
        }
        let (outside, rest): (Vec<_>, Vec<_>) = elements.iter().cloned().partition(is_outside);
        let (bsim, built_in): (Vec<_>, Vec<_>) = rest.into_iter().partition(is_bsim);
        let mut batches = ohmic_models::build(&built_in, options, layout, warnings)?;
        batches.extend(ohmic_bsim::build(&bsim, options, layout, warnings)?);
        for library in &self.libraries {
            let kinds = library.kinds();
            let own = |spec: &&ElementSpec| {
                spec.model.as_ref().is_some_and(|card| kinds.contains(&card.kind))
            };
            let elements: Vec<ElementSpec> = outside.iter().filter(own).cloned().collect();
            batches.extend(library.build(&elements, options, layout)?);
        }
        Ok(batches)
    }
}
