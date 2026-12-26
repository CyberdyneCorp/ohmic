//! The hook for device models that come from outside this program.
//!
//! A front end may [`install`] one host. A netlist names files that the host
//! opens, and each file offers models for `N` elements. Without a host such a
//! netlist is refused, and nothing else changes.
//!
//! `ohmic_osdi` installs a host that loads compiled Verilog-A files. A host need not
//! read files: one that knows models written in Rust can take the path as a name.
//! The [guide to the library](https://cyberdynecorp.github.io/ohmic/docs/library/devices/) has one.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use ohmic_base::SimResult;

use crate::{DeviceBatch, ElementSpec, Layout, Options};

/// The parameter under which an element inside subcircuits with `m` gets the
/// number of copies that they stand for. A netlist cannot write this name, as
/// `$` begins a comment, so it never collides with an `m` of the model itself.
pub const COPIES: &str = "$mfactor";

/// Opens files that hold device models.
pub trait ModelHost: Send + Sync {
    /// Opens the file at `path`, or says why that is not possible.
    fn open(&self, path: &Path) -> Result<Arc<dyn ModelLibrary>, String>;
}

/// The models of one file.
pub trait ModelLibrary: Send + Sync {
    /// The types that a `.model` statement can name, in lower case.
    fn kinds(&self) -> Vec<String>;

    /// Builds elements whose model cards have one of these types, and sets
    /// their temperature. Multiplies each by its [`COPIES`], if it has them. Everything the models do not accept is an error that
    /// names the element.
    fn build(
        &self,
        elements: &[ElementSpec],
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Vec<Box<dyn DeviceBatch>>>;
}

/// One host for the whole process: native code that has been loaded belongs to
/// the process too, and netlists are compiled again on many threads in a sweep.
static HOST: OnceLock<Box<dyn ModelHost>> = OnceLock::new();

/// Sets the host. Returns false, and changes nothing, when there is one already.
pub fn install(host: Box<dyn ModelHost>) -> bool {
    HOST.set(host).is_ok()
}

/// The installed host, if any.
#[must_use]
pub fn host() -> Option<&'static dyn ModelHost> {
    HOST.get().map(AsRef::as_ref)
}
