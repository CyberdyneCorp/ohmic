//! The models of a file for a circuit.

use std::sync::Arc;

use ohmic_base::SimResult;
use ohmic_device::outside::ModelLibrary;
use ohmic_device::{DeviceBatch, ElementSpec, Layout, Options};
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

    fn build(
        &self,
        elements: &[ElementSpec],
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Vec<Box<dyn DeviceBatch>>> {
        let mut batches: Vec<Box<dyn DeviceBatch>> = Vec::new();
        let kinds = self.kinds();
        for (model, kind) in self.0.iter().zip(&kinds) {
            let is_own =
                |spec: &&ElementSpec| spec.model.as_ref().is_some_and(|card| card.kind == *kind);
            let own: Vec<&ElementSpec> = elements.iter().filter(is_own).collect();
            if !own.is_empty() {
                let batch = ModelBatch::new(Arc::clone(model), &own, options, layout)?;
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
}
