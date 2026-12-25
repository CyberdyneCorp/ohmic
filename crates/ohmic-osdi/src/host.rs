//! Connects this crate to the netlist compiler.

use std::path::Path;
use std::sync::Arc;

use ohmic_base::SimResult;
use ohmic_device::outside::{self, ModelHost, ModelLibrary};
use ohmic_device::{DeviceBatch, ElementSpec, Layout, ModelCard, Options};

use crate::batch::OsdiBatch;
use crate::native::{self, Module};
use crate::parameters::device_error;

/// Opens `.osdi` files.
#[derive(Clone, Copy, Debug, Default)]
pub struct OsdiHost;

/// Lets every netlist of this process load `.osdi` files. Calling it again has
/// no effect.
pub fn install() {
    // Another host can only be there because the program chose it instead.
    let _ = outside::install(Box::new(OsdiHost));
}

impl ModelHost for OsdiHost {
    /// Runs the native code of the file; see the notes on [this crate](crate).
    fn open(&self, path: &Path) -> Result<Arc<dyn ModelLibrary>, String> {
        let modules = native::open(path)?;
        if modules.is_empty() {
            return Err("it has no models".to_owned());
        }
        Ok(Arc::new(OsdiLibrary { modules }))
    }
}

struct OsdiLibrary {
    modules: &'static [Module],
}

impl ModelLibrary for OsdiLibrary {
    fn kinds(&self) -> Vec<String> {
        self.modules.iter().map(|module| module.name.to_lowercase()).collect()
    }

    /// Makes one batch for each model card.
    fn build(
        &self,
        elements: &[ElementSpec],
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Vec<Box<dyn DeviceBatch>>> {
        let mut groups: Vec<(&Arc<ModelCard>, Vec<&ElementSpec>)> = Vec::new();
        for spec in elements {
            let card = spec
                .model
                .as_ref()
                .ok_or_else(|| device_error(&spec.name, "this element needs a model"))?;
            match groups.iter_mut().find(|(known, _)| Arc::ptr_eq(known, card)) {
                Some((_, group)) => group.push(spec),
                None => groups.push((card, vec![spec])),
            }
        }
        let mut batches: Vec<Box<dyn DeviceBatch>> = Vec::new();
        for (card, group) in groups {
            let module = self
                .modules
                .iter()
                .find(|module| module.name.to_lowercase() == card.kind)
                .ok_or_else(|| {
                    device_error(&group[0].name, format!("there is no model `{}`", card.kind))
                })?;
            batches.push(Box::new(OsdiBatch::new(module, card, &group, options, layout)?));
        }
        Ok(batches)
    }
}
