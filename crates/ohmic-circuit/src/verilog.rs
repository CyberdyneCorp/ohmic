//! Reads Verilog-A files for `.hdl`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use ohmic_base::{Diagnostic, SourceId};
use ohmic_veriloga::{IncludedFile, Models, Options, Problem, SourceFiles, Sources, compile};

use crate::SourceFile;
use crate::context::{LoadContext, NetlistFiles};
use crate::source::decode;

/// How many compiled files a cache holds.
const KEPT: usize = 64;

/// Compiled Verilog-A files, so that circuits which are built again and again need not
/// compile them each time. Clones share their contents. A file is compiled again when
/// its text, that of a file it includes or a macro is different.
#[derive(Clone, Debug, Default)]
pub struct ModelCache(Arc<Mutex<Vec<Compiled>>>);

/// The models of a file.
#[derive(Clone, Debug)]
pub(crate) struct Compiled {
    key: Key,
    /// The files that it asked for, and what it got.
    included: Vec<Found>,
    pub(crate) models: Arc<Models>,
    pub(crate) messages: Messages,
}

#[derive(Clone, Debug, PartialEq)]
struct Key {
    /// The folder decides what an include means.
    path: PathBuf,
    text: String,
    defines: Vec<(String, String)>,
    limits: ohmic_veriloga::Limits,
}

/// A path and the text of the file there, if there is one.
type Found = (PathBuf, Option<String>);

/// What the compiler says, with the texts that it is about.
#[derive(Clone, Debug, Default)]
pub(crate) struct Messages {
    diagnostics: Vec<Diagnostic>,
    files: Arc<Vec<SourceFile>>,
}

impl Messages {
    fn new(problems: &[Problem], sources: &Sources) -> Self {
        if problems.is_empty() {
            return Self::default();
        }
        let files = sources.files.iter().map(|file| SourceFile {
            path: PathBuf::from(&file.name),
            text: file.text.to_string(),
        });
        let diagnostics = problems.iter().map(|problem| {
            let mut diagnostic = problem.diagnostic();
            // How the text came there matters as much as the advice.
            let steps = sources.trail(problem.place).into_iter();
            let steps = steps.map(|step| format!("{}: {}", step.text, sources.describe(step.span)));
            let lines: Vec<String> = steps.chain(diagnostic.help.take()).collect();
            diagnostic.help = (!lines.is_empty()).then(|| lines.join("; "));
            diagnostic
        });
        Self { diagnostics: diagnostics.collect(), files: Arc::new(files.collect()) }
    }

    /// The messages and texts for a list of sources that has `count` already.
    pub(crate) fn after(&self, count: usize) -> (Vec<Diagnostic>, &[SourceFile]) {
        let mut diagnostics = self.diagnostics.clone();
        for diagnostic in &mut diagnostics {
            diagnostic.span.source = SourceId(diagnostic.span.source.0 + count as u32);
        }
        (diagnostics, &self.files)
    }
}

/// The files of the netlist, as the compiler sees them. Remembers all that it gave.
#[derive(Debug)]
struct Included<'a> {
    files: &'a dyn NetlistFiles,
    given: Mutex<Vec<Found>>,
}

/// The text of a file, or nothing if there is none.
fn text_of(files: &dyn NetlistFiles, path: &Path) -> Result<Option<String>, String> {
    let Ok(identity) = files.locate(path) else { return Ok(None) };
    files.read(&identity).map(|bytes| Some(decode(bytes))).map_err(|error| error.to_string())
}

impl SourceFiles for Included<'_> {
    fn read(&self, path: &str, from: &str) -> Result<Option<IncludedFile>, String> {
        let folder = Path::new(from).parent().unwrap_or(Path::new(""));
        let path = folder.join(path);
        let text = text_of(self.files, &path)?;
        let mut given = self.given.lock().unwrap_or_else(PoisonError::into_inner);
        given.push((path.clone(), text.clone()));
        Ok(text.map(|text| IncludedFile { name: path.display().to_string(), text }))
    }
}

/// Compiles the text of the file at `path`, unless the cache has it.
pub(crate) fn load(
    path: &Path,
    text: String,
    defines: Vec<(String, String)>,
    context: &LoadContext,
) -> Result<Compiled, Messages> {
    let files = &*context.files;
    let limits = context.limits.models;
    let key = Key { path: path.to_owned(), text, defines, limits };
    let is_same = |(path, text): &Found| text_of(files, path).as_ref() == Ok(text);
    let cache = || context.models.0.lock().unwrap_or_else(PoisonError::into_inner);
    let known = cache().iter().find(|known| known.key == key).cloned();
    if let Some(known) = known.filter(|known| known.included.iter().all(is_same)) {
        return Ok(known);
    }
    let included = Included { files, given: Mutex::default() };
    let options = Options { defines: key.defines.clone(), limits };
    let name = path.display().to_string();
    let library = match compile(&name, &key.text, &included, &options) {
        Ok(library) => library,
        Err(failure) => return Err(Messages::new(&failure.problems, &failure.sources)),
    };
    let messages = Messages::new(&library.warnings, &library.sources);
    let models = Arc::new(Models::new(library, &limits));
    let included = included.given.into_inner().unwrap_or_else(PoisonError::into_inner);
    let compiled = Compiled { key, included, models, messages };
    let mut cache = cache();
    cache.retain(|known| known.key != compiled.key);
    if cache.len() >= KEPT {
        cache.remove(0);
    }
    cache.push(compiled.clone());
    Ok(compiled)
}
