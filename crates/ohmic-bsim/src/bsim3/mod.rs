//! BSIM3: `level` 8 or 49, versions 3.2 to 3.3.
//!
//! The equations are not written yet: every element is refused.

mod instance;

use ohmic_base::SimResult;
use ohmic_device::{BuildWarning, DeviceBatch, ElementSpec, Layout, Options};
use ohmic_models::kit::device_error;

use crate::version::Bsim3;
use instance::Instance;

/// Collects the BSIM3 transistors of a circuit.
#[derive(Debug, Default)]
pub(crate) struct Builder {}

impl Builder {
    /// Builds one element, whose card asks for `release`.
    pub(crate) fn add(
        &mut self,
        spec: &ElementSpec,
        _release: Bsim3,
        _options: &Options,
        _layout: &mut dyn Layout,
        _warnings: &mut Vec<BuildWarning>,
    ) -> SimResult<()> {
        Instance::read(spec)?;
        Err(device_error(&spec.name, "BSIM3 (`level` 8 or 49) is not finished yet"))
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
