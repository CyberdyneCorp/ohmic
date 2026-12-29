//! The hook for device models that are no part of this program.
//!
//! A netlist names models with `.hdl name`, for use by `N` elements. A front end may
//! [`install`] one host with models of its own, written in Rust. The host is asked for
//! every name first. What it does not know is the path of a Verilog-A file, which
//! `ohmic_circuit` compiles.
//!
//! The [guide to the library](https://cyberdynecorp.github.io/ohmic/docs/library/devices/)
//! has an example of a host.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use ohmic_base::{CancelToken, SimResult};

use crate::{BuildWarning, DeviceBatch, ElementSpec, Layout, Options};

/// The parameter under which an element inside subcircuits with `m` gets the
/// number of copies that they stand for. A netlist cannot write this name, as
/// `$` begins a comment, so it never collides with an `m` of the model itself.
pub const COPIES: &str = "$mfactor";

/// Has device models of its own.
pub trait ModelHost: Send + Sync {
    /// Gives the models that a netlist calls `path`, which was joined to the folder of
    /// the netlist. Without a value it is not a name of this host, but that of a file.
    /// An error says why the models cannot be used.
    fn open(&self, path: &Path) -> Result<Option<Arc<dyn ModelLibrary>>, String>;
}

/// What building the models of one circuit may still take, for all libraries together.
#[derive(Clone, Debug)]
pub struct Allowance {
    /// Checked between devices.
    pub cancel: CancelToken,
    /// Values that models may calculate, which bounds the size of programs made for them.
    pub values: usize,
}

/// Models that belong together, such as those of one file.
pub trait ModelLibrary: Send + Sync {
    /// The types that a `.model` statement can name, in lower case.
    fn kinds(&self) -> Vec<String>;

    /// Whether a type of these has nodes that a netlist can connect. An element of one that has
    /// none is written without nodes.
    fn has_terminals(&self, _kind: &str) -> bool {
        true
    }

    /// Builds elements whose model cards have one of these types, and sets
    /// their temperature. Multiplies each by its [`COPIES`], if it has them. Everything the models do not accept is an error that
    /// names the element.
    fn build(
        &self,
        elements: &[ElementSpec],
        options: &Options,
        layout: &mut dyn Layout,
        allowance: &mut Allowance,
    ) -> SimResult<Vec<Box<dyn DeviceBatch>>>;

    /// What the user should know about the parameters of elements that could be built.
    fn remarks(&self, _elements: &[ElementSpec]) -> Vec<BuildWarning> {
        Vec::new()
    }
}

/// One host for the whole process, since netlists are compiled again on many threads in
/// a sweep.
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
