//! What a netlist may reach and how much it may cost while it is loaded.
//!
//! A netlist from the person at the keyboard may read any file. One that came
//! over a network may not, so a program can put its own [`NetlistFiles`] and
//! tighter [`LoadLimits`] into a [`LoadContext`].

use std::collections::BTreeSet;
use std::fmt::Debug;
use std::io::{Error, ErrorKind, Read, Result};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use ohmic_base::{CancelToken, Dialect};
use ohmic_device::outside::Allowance;

pub use ohmic_verilog::Limits as ModuleLimits;
pub use ohmic_veriloga::Limits as ModelLimits;

pub use crate::verilog::ModelCache;

/// Largest file in bytes. This also keeps positions within 32 bits.
pub(crate) const MAX_BYTES: u64 = 256 << 20;

/// Longest name that [`plain_path`] accepts.
const LONGEST_NAME: usize = 512;

/// Finds and reads every file that a netlist names: includes, library
/// sections, Verilog-A models and the tables of digital sources. The errors are shown to
/// whoever wrote the netlist.
///
/// The [guide to the library](https://cyberdynecorp.github.io/ohmic/docs/library/loading/#files-from-memory)
/// has a complete example with files in memory.
pub trait NetlistFiles: Debug + Send + Sync {
    /// Finds the file that a statement means by `path`, which was joined to the
    /// folder of the file that names it. The result identifies the file: two
    /// paths to one file must give the same.
    fn locate(&self, path: &Path) -> Result<PathBuf>;

    /// Finds a file whose name differs from that of `path` only by upper and
    /// lower case, as programs on Windows do. By default there is none.
    fn locate_any_case(&self, path: &Path) -> Option<PathBuf> {
        let _ = path;
        None
    }

    /// The folders inside the one at `path`, in a fixed order. They are only needed to find the
    /// Verilog-A sources of [compiled models](crate::source_of) that have a folder each. By
    /// default there are none.
    fn folders_in(&self, path: &Path) -> Vec<PathBuf> {
        let _ = path;
        Vec::new()
    }

    /// Reads a file that [`locate`](Self::locate) found.
    fn read(&self, identity: &Path) -> Result<Vec<u8>>;

    /// The files that were read so far, for a program that must not write over them. By default
    /// nobody remembers them, as [`RememberedFiles`] does.
    fn read_so_far(&self) -> Vec<PathBuf> {
        Vec::new()
    }
}

/// Every file that the program itself may read.
#[derive(Clone, Copy, Debug, Default)]
pub struct AnyFile;

impl NetlistFiles for AnyFile {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        path.canonicalize()
    }

    fn locate_any_case(&self, path: &Path) -> Option<PathBuf> {
        let (folder, name) = (path.parent()?, path.file_name()?);
        let folder = if folder.as_os_str().is_empty() { Path::new(".") } else { folder };
        let mut found: Vec<_> = std::fs::read_dir(folder)
            .ok()?
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|other| other.file_name().is_some_and(|other| other.eq_ignore_ascii_case(name)))
            .collect();
        // The order in a folder is not fixed.
        found.sort();
        found.first()?.canonicalize().ok()
    }

    fn folders_in(&self, path: &Path) -> Vec<PathBuf> {
        let entries = std::fs::read_dir(path).into_iter().flatten().flatten();
        let mut found: Vec<_> =
            entries.map(|entry| entry.path()).filter(|path| path.is_dir()).collect();
        found.sort();
        found
    }

    fn read(&self, identity: &Path) -> Result<Vec<u8>> {
        read_ordinary(identity)
    }
}

/// Every file that the program itself may read, like [`AnyFile`], with a list of those that it
/// has read.
#[derive(Debug, Default)]
pub struct RememberedFiles(Mutex<BTreeSet<PathBuf>>);

impl RememberedFiles {
    /// Adds a file that the program has read by itself.
    pub fn remember(&self, path: &Path) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).insert(path.to_owned());
    }
}

impl NetlistFiles for RememberedFiles {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        AnyFile.locate(path)
    }

    fn locate_any_case(&self, path: &Path) -> Option<PathBuf> {
        AnyFile.locate_any_case(path)
    }

    fn folders_in(&self, path: &Path) -> Vec<PathBuf> {
        AnyFile.folders_in(path)
    }

    fn read(&self, identity: &Path) -> Result<Vec<u8>> {
        self.remember(identity);
        AnyFile.read(identity)
    }

    fn read_so_far(&self) -> Vec<PathBuf> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).iter().cloned().collect()
    }
}

/// Reads an ordinary file of at most 256 MiB. A device such as `/dev/zero`
/// never ends, so the kind is checked first.
pub fn read_ordinary(path: &Path) -> Result<Vec<u8>> {
    if !path.metadata()?.is_file() {
        return Err(Error::other("it is not an ordinary file"));
    }
    let length = path.metadata()?.len().min(MAX_BYTES + 1);
    let mut bytes = Vec::with_capacity(length as usize + 1);
    std::fs::File::open(path)?.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(Error::other(format!("it is larger than {} MiB", MAX_BYTES >> 20)));
    }
    Ok(bytes)
}

/// For [`NetlistFiles`] that serve a fixed set of files: checks that `path` consists of ordinary names only, and returns it without
/// `.` parts. Signs with a meaning on some system are refused on all.
pub fn plain_path(path: &Path) -> Result<PathBuf> {
    let refuse = |why: &str| Err(Error::new(ErrorKind::InvalidInput, why.to_owned()));
    let Some(text) = path.to_str() else { return refuse("the name is not valid text") };
    if text.len() > LONGEST_NAME {
        return refuse("the name is too long");
    }
    if text.contains(['\\', ':']) || text.contains(char::is_control) {
        return refuse("a file name cannot contain `\\`, `:` or control characters here");
    }
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(name) => clean.push(name),
            Component::CurDir => {}
            Component::ParentDir => return refuse("`..` is not allowed here"),
            Component::RootDir | Component::Prefix(_) => {
                return refuse("only relative paths are allowed here");
            }
        }
    }
    if clean.as_os_str().is_empty() { refuse("the name is empty") } else { Ok(clean) }
}

/// For [`NetlistFiles::folders_in`] of a fixed set of files: the folders directly inside
/// `folder` that the files with these paths are in.
pub fn folders_among<'a>(files: impl Iterator<Item = &'a PathBuf>, folder: &Path) -> Vec<PathBuf> {
    let plain = folder.strip_prefix(".").unwrap_or(folder);
    let inner = files.filter_map(|file| {
        let mut rest = file.strip_prefix(plain).ok()?.components();
        let first = rest.next()?;
        rest.next().map(|_| folder.join(first))
    });
    inner.collect::<BTreeSet<_>>().into_iter().collect()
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
    /// Numbers of all elements and models that have more than 100: the points of waveforms,
    /// of tables in expressions and over the frequency, and of lines. Every copy of a
    /// subcircuit counts.
    pub table_values: usize,
    /// How large the models in each Verilog-A file may be. A file with digital Verilog may
    /// have as much text.
    pub models: ModelLimits,
    /// How large all modules of digital Verilog may be together once they are written out,
    /// and how long one of them may work at one point of time.
    pub modules: ModuleLimits,
    /// Bytes that code models read from files, without the first time for each
    /// file. Every model keeps its own copy of most files. Those that digital
    /// devices of `PSpice` read again have the same limit, counted apart, and so has all
    /// that digital Verilog reads with `$readmemh`.
    pub repeated_bytes: usize,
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
            table_values: 500_000_000,
            models: ModelLimits::default(),
            modules: ModuleLimits::default(),
            repeated_bytes: 1 << 30,
        }
    }
}

/// The surroundings in which a netlist is loaded. The default is right for a netlist
/// of the person who runs the program. For one from somebody else, set `files`,
/// `limits` and `cancel`:
///
/// ```
/// use ohmic_circuit::{LoadContext, LoadLimits};
///
/// let limits = LoadLimits { elements: 1_000, ..LoadLimits::default() };
/// let context = LoadContext { limits, ..LoadContext::default() };
/// # assert_eq!(context.limits.elements, 1_000);
/// ```
#[derive(Clone, Debug)]
pub struct LoadContext {
    /// Where files come from.
    pub files: Arc<dyn NetlistFiles>,
    /// How large the netlist may be.
    pub limits: LoadLimits,
    /// Stops the loading when cancelled, which is then reported as an error.
    pub cancel: CancelToken,
    /// The program that the netlist was written for. Without one, the netlist
    /// decides with `.options dialect=...`, or else `usual_dialect` does.
    pub dialect: Option<Dialect>,
    /// The dialect when neither `dialect` nor the netlist names one.
    pub usual_dialect: Dialect,
    /// Where files are looked for that are not beside the one that names them: `sourcepath` of
    /// ngspice.
    pub folders: Vec<PathBuf>,
    /// Statements to read as if they ended the main netlist, such as `.tran 1u 1m`.
    pub statements: Vec<String>,
    /// Files with Verilog-A, each read as with `.hdl` if a `.model` needs one of its modules.
    /// Those of the compiled models that the netlist or its script names are found without this.
    pub models_at_hand: Vec<PathBuf>,
    /// The variables that the names of files may have, as in `$PDK_ROOT/models.lib`. There are
    /// none unless a program gives those of its environment.
    pub variable: fn(&str) -> Option<String>,
    /// Whether to prepare for reporting the current into every terminal. This
    /// takes one more evaluation of the devices for every time point.
    pub terminal_currents: bool,
    /// Whether the program shows what `.option acct` and `seedinfo` ask for. If not, they give a
    /// warning.
    pub shows_statistics: bool,
    /// The Verilog files that were compiled before. Clones of a context share them.
    pub models: ModelCache,
}

impl LoadContext {
    /// What building the models of one circuit may take.
    pub(crate) fn allowance(&self) -> Allowance {
        Allowance { cancel: self.cancel.clone(), values: self.limits.models.values }
    }
}

impl LoadContext {
    /// Reads a whole file. The error says why that is not possible.
    pub(crate) fn read_text(&self, path: &Path) -> Result<String> {
        let bytes = self.files.read(&self.files.locate(path)?)?;
        String::from_utf8(bytes).map_err(|_| Error::other("it is not valid UTF-8 text"))
    }
}

/// Puts the values of variables such as `$KIT` or `${KIT}` in their places, or returns the name
/// of one that has none.
pub fn with_variables(
    text: &str,
    variable: &dyn Fn(&str) -> Option<String>,
) -> std::result::Result<String, String> {
    let mut parts = text.split('$');
    let mut done = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let (name, rest) = match part.strip_prefix('{').and_then(|part| part.split_once('}')) {
            Some(found) => found,
            None => part.split_at(part.find(|c| !is_name(c)).unwrap_or(part.len())),
        };
        done += &variable(name).ok_or_else(|| name.to_owned())?;
        done += rest;
    }
    Ok(done)
}

/// Reads any file, for netlists of the person who runs the program.
impl Default for LoadContext {
    fn default() -> Self {
        let cancel = CancelToken::default();
        Self {
            files: Arc::new(AnyFile),
            limits: LoadLimits::default(),
            cancel,
            dialect: None,
            usual_dialect: Dialect::default(),
            folders: Vec::new(),
            statements: Vec::new(),
            models_at_hand: Vec::new(),
            variable: |_| None,
            terminal_currents: false,
            shows_statistics: true,
            models: ModelCache::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_relative_names_pass() {
        for (name, expected) in [
            ("a.lib", Some("a.lib")),
            ("./models//b/./c.inc", Some("models/b/c.inc")),
            ("with space.inc", Some("with space.inc")),
            ("..a", Some("..a")),
            ("", None),
            (".", None),
            ("..", None),
            ("../a", None),
            ("a/../b", None),
            ("/etc/passwd", None),
            ("//etc/passwd", None),
            ("C:\\x", None),
            ("C:x", None),
            ("..\\x", None),
            ("a\0b", None),
            ("a\nb", None),
        ] {
            assert_eq!(plain_path(Path::new(name)).ok(), expected.map(PathBuf::from), "{name:?}");
        }
        assert!(plain_path(Path::new(&"a".repeat(LONGEST_NAME + 1))).is_err());
    }
}
