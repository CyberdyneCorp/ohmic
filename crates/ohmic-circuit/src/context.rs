//! What a netlist may reach and how much it may cost while it is loaded.
//!
//! A netlist from the person at the keyboard may read any file. One that came
//! over a network may not, so a program can put its own [`NetlistFiles`] and
//! tighter [`LoadLimits`] into a [`LoadContext`].

use std::fmt::Debug;
use std::io::{Error, Read, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::CancelToken;

/// Largest file in bytes. This also keeps positions within 32 bits.
pub(crate) const MAX_BYTES: u64 = 256 << 20;

/// Finds and reads every file that a netlist names: includes, library
/// sections and the tables of digital sources. The errors are shown to
/// whoever wrote the netlist.
pub trait NetlistFiles: Debug + Send + Sync {
    /// Finds the file that a statement means by `path`, which was joined to the
    /// folder of the file that names it. The result identifies the file: two
    /// paths to one file must give the same.
    fn locate(&self, path: &Path) -> Result<PathBuf>;

    /// Reads a file that [`locate`](Self::locate) found.
    fn read(&self, identity: &Path) -> Result<Vec<u8>>;

    /// Whether `.osdi` may load compiled models, which run as native code.
    fn allows_compiled_models(&self) -> bool {
        true
    }
}

/// Every file that the program itself may read.
#[derive(Clone, Copy, Debug, Default)]
pub struct AnyFile;

impl NetlistFiles for AnyFile {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        path.canonicalize()
    }

    fn read(&self, identity: &Path) -> Result<Vec<u8>> {
        read_ordinary(identity)
    }
}

/// Reads an ordinary file of at most 256 MiB. A device such as `/dev/zero`
/// never ends, so the kind is checked first.
pub fn read_ordinary(path: &Path) -> Result<Vec<u8>> {
    if !path.metadata()?.is_file() {
        return Err(Error::other("it is not an ordinary file"));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(Error::other(format!("it is larger than {} MiB", MAX_BYTES >> 20)));
    }
    Ok(bytes)
}

/// The most that a netlist may ask for before it is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoadLimits {
    /// Statements, counted again for every repeated include.
    pub statements: usize,
    /// Include statements that are followed, repetitions counted.
    pub includes: usize,
    /// Elements after subcircuits are expanded.
    pub elements: usize,
    /// Subcircuit instances. Each needs memory even when it is empty.
    pub instances: usize,
    /// Values of all `.step` statements together.
    pub step_values: usize,
}

/// Room for the largest circuits that fit into the memory of one computer.
impl Default for LoadLimits {
    fn default() -> Self {
        Self {
            statements: 5_000_000,
            includes: 100_000,
            elements: 5_000_000,
            instances: 2_000_000,
            step_values: 10_000_000,
        }
    }
}

/// The surroundings in which a netlist is loaded.
#[derive(Clone, Debug)]
pub struct LoadContext {
    /// Where files come from.
    pub files: Arc<dyn NetlistFiles>,
    /// How large the netlist may be.
    pub limits: LoadLimits,
    /// Stops the loading when cancelled, which is then reported as an error.
    pub cancel: CancelToken,
}

/// Reads any file, for netlists of the person who runs the program.
impl Default for LoadContext {
    fn default() -> Self {
        let cancel = CancelToken::default();
        Self { files: Arc::new(AnyFile), limits: LoadLimits::default(), cancel }
    }
}
