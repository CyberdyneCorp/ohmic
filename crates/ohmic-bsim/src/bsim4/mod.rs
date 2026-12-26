//! BSIM4: `level` 14 or 54, versions 4.0 to 4.8.
//!
//! The equations are not written yet: every element is refused.

mod card;
mod check;
mod instance;
mod maths;
mod names;
mod oxide;
mod poly;
mod setup;
mod size;
mod sized;

use ohmic_base::SimResult;
use ohmic_device::{BuildWarning, DeviceBatch, ElementSpec, Layout, Options};
use ohmic_models::kit::device_error;

use crate::version::Bsim4;
use instance::Instance;

/// Collects the BSIM4 transistors of a circuit.
#[derive(Debug, Default)]
pub(crate) struct Builder {}

impl Builder {
    /// Builds one element, whose card asks for `release`.
    pub(crate) fn add(
        &mut self,
        spec: &ElementSpec,
        release: Bsim4,
        _options: &Options,
        _layout: &mut dyn Layout,
        _warnings: &mut Vec<BuildWarning>,
    ) -> SimResult<()> {
        Instance::read(spec, release)?;
        Err(device_error(&spec.name, "BSIM4 (`level` 14 or 54) is not finished yet"))
    }

    /// Adds the batch of all elements, if there are any.
    pub(crate) fn finish(
        self,
        _options: &Options,
        _batches: &mut Vec<Box<dyn DeviceBatch>>,
    ) -> SimResult<()> {
        Ok(())
    }
}
