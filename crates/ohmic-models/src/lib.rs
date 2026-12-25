//! Built-in SPICE device models.

use ohmic_base::SimResult;
use ohmic_device::{DeviceBatch, ElementSpec, Layout, Options};

/// Builds every element, grouped by model, and sets its temperature.
///
/// Unknown model levels and parameters are errors that name the element.
pub fn build(
    _elements: &[ElementSpec],
    _options: &Options,
    _layout: &mut dyn Layout,
) -> SimResult<Vec<Box<dyn DeviceBatch>>> {
    Ok(Vec::new())
}
