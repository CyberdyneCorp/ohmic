//! The models of a file for a circuit.

use std::sync::Arc;

use ohmic_base::SimResult;
use ohmic_device::outside::{Allowance, ModelLibrary};
use ohmic_device::{BuildWarning, DeviceBatch, ElementSpec, Layout, ModelCard, Options};
use ohmic_models::kit::device_error;

use super::{Model, ModelBatch};
use crate::Limits;
use crate::form::Library;

/// The modules of a compiled file, ready for `N` elements.
///
/// Programs for the devices are made when a circuit is built, and kept for the next
/// one. So keep the models as long as circuits may be built again.
#[derive(Debug)]
pub struct Models(Vec<Arc<Model>>);

impl Models {
    /// Prepares every module of a file.
    #[must_use]
    pub fn new(library: Library, limits: &Limits) -> Self {
        let library = Arc::new(library);
        let modules = 0..library.modules.len();
        let model = |index| Arc::new(Model::new(Arc::clone(&library), index, limits.values));
        Self(modules.map(model).collect())
    }
}

impl ModelLibrary for Models {
    fn kinds(&self) -> Vec<String> {
        self.0.iter().map(|model| model.module().name.to_lowercase()).collect()
    }

    fn has_terminals(&self, kind: &str) -> bool {
        let mut modules = self.0.iter().map(|model| model.module());
        modules.all(|module| module.terminals > 0 || module.name.to_lowercase() != kind)
    }

    fn build(
        &self,
        elements: &[ElementSpec],
        options: &Options,
        layout: &mut dyn Layout,
        allowance: &mut Allowance,
    ) -> SimResult<Vec<Box<dyn DeviceBatch>>> {
        let mut batches: Vec<Box<dyn DeviceBatch>> = Vec::new();
        let kinds = self.kinds();
        for (model, kind) in self.0.iter().zip(&kinds) {
            let is_own =
                |spec: &&ElementSpec| spec.model.as_ref().is_some_and(|card| card.kind == *kind);
            let own: Vec<&ElementSpec> = elements.iter().filter(is_own).collect();
            if !own.is_empty() {
                let batch = ModelBatch::new(Arc::clone(model), &own, options, layout, allowance)?;
                batches.push(Box::new(batch));
            }
        }
        let is_lost = |spec: &&ElementSpec| {
            spec.model.as_ref().is_none_or(|card| !kinds.contains(&card.kind))
        };
        match elements.iter().find(is_lost) {
            Some(spec) => Err(device_error(&spec.name, "this file has no such model")),
            None => Ok(batches),
        }
    }

    fn remarks(&self, elements: &[ElementSpec]) -> Vec<BuildWarning> {
        let mut cards: Vec<&Arc<ModelCard>> = Vec::new();
        let mut warnings = Vec::new();
        for spec in elements {
            let Some(card) = &spec.model else { continue };
            let is_own = |model: &&Arc<Model>| model.module().name.to_lowercase() == card.kind;
            let Some(model) = self.0.iter().find(is_own) else { continue };
            let is_new = !cards.iter().any(|known| Arc::ptr_eq(known, card));
            let of_card = if is_new { model.roundings(&card.params) } else { Vec::new() };
            cards.extend(is_new.then_some(card));
            let of_card = of_card.into_iter().map(|found| (Some(card.name.clone()), found));
            let own = model.roundings(&spec.params).into_iter().map(|found| (None, found));
            warnings.extend(of_card.chain(own).map(|(model, (parameter, message))| BuildWarning {
                instance: spec.name.clone(),
                model,
                parameter,
                message,
            }));
        }
        warnings
    }
}
