//! Reads the files of `.hdl`: Verilog-A, digital Verilog if the name ends in `.v`,
//! SystemVerilog if it ends in `.sv`, and
//! Verilog-AMS if it ends in `.vams`.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use ohmic_base::{Diagnostic, SourceId};
use ohmic_verilog::Library;
use ohmic_veriloga::{
    Failure, IncludedFile, Models, Options, Problem, SourceFiles, Sources, compile,
};

use crate::SourceFile;
use crate::context::{LoadContext, NetlistFiles};
use crate::modules::is_system;
use crate::source::decode;

/// How many compiled files a cache holds.
const KEPT: usize = 64;

/// Compiled files of Verilog-A and digital Verilog, so that circuits which are built again
/// and again need not compile them each time. Clones share their contents. A file is
/// compiled again when its text, that of a file it includes or a macro is different.
#[derive(Clone, Debug, Default)]
pub struct ModelCache {
    models: Kept<Models>,
    modules: Kept<Library>,
    /// Files of Verilog-AMS. Those that have only Verilog-A are `None`, and among `models`.
    mixed: Kept<Option<Arc<Library>>>,
}

impl ModelCache {
    /// The files of Verilog-A that netlists used, with those that they include. Of two texts of one
    /// file, the one that was used last comes later.
    #[must_use]
    pub fn texts(&self) -> Vec<(PathBuf, Arc<str>)> {
        let models = self.models.0.lock().unwrap_or_else(PoisonError::into_inner);
        let files = models.iter().flat_map(|known| {
            let included =
                known.included.iter().filter_map(|(path, text)| Some((path, text.as_ref()?)));
            std::iter::once((&known.key.path, &known.key.text)).chain(included)
        });
        files.map(|(path, text)| (path.clone(), text.as_str().into())).collect()
    }
}

/// The files of one language. Those that were used last stand at the end.
#[derive(Debug)]
struct Kept<T>(Arc<Mutex<Vec<Compiled<T>>>>);

impl<T> Clone for Kept<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

/// What a file has.
#[derive(Debug)]
pub(crate) struct Compiled<T> {
    key: Key,
    /// The files that it asked for, and what it got.
    included: Vec<Found>,
    pub(crate) contents: Arc<T>,
    pub(crate) messages: Messages,
}

impl<T> Clone for Compiled<T> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            included: self.included.clone(),
            contents: Arc::clone(&self.contents),
            messages: self.messages.clone(),
        }
    }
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
        Self { diagnostics: diagnostics(problems, sources), files: Arc::new(texts(sources)) }
    }

    /// The messages and texts for a list of sources that has `count` already.
    pub(crate) fn after(&self, count: usize) -> (Vec<Diagnostic>, &[SourceFile]) {
        let mut diagnostics = self.diagnostics.clone();
        move_after(&mut diagnostics, count);
        (diagnostics, &self.files)
    }
}

/// The files of a compiler as those of a netlist.
pub(crate) fn texts(sources: &Sources) -> Vec<SourceFile> {
    let files = sources.files.iter();
    files
        .map(|file| SourceFile { path: PathBuf::from(&file.name), text: Arc::clone(&file.text) })
        .collect()
}

/// The messages of a compiler, for the sources that it had.
pub(crate) fn diagnostics(problems: &[Problem], sources: &Sources) -> Vec<Diagnostic> {
    let shown = problems.iter().map(|problem| {
        let mut diagnostic = problem.diagnostic();
        // How the text came there matters as much as the advice.
        let steps = sources.trail(problem.place).into_iter();
        let steps = steps.map(|step| format!("{}: {}", step.text, sources.describe(step.span)));
        let lines: Vec<String> = steps.chain(diagnostic.help.take()).collect();
        diagnostic.help = (!lines.is_empty()).then(|| lines.join("; "));
        diagnostic
    });
    shown.collect()
}

/// Lets messages point into a list where their sources come after `count` others.
pub(crate) fn move_after(diagnostics: &mut [Diagnostic], count: usize) {
    for diagnostic in diagnostics {
        diagnostic.span.source = SourceId(diagnostic.span.source.0 + count as u32);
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
) -> Result<Compiled<Models>, Messages> {
    let key = Key { path: path.to_owned(), text, defines, limits: context.limits.models };
    context.models.models.load(key, context, |name, text, files, options| {
        let library = compile(name, text, files, options)?;
        let messages = Messages::new(&library.warnings, &library.sources);
        Ok((Models::new(library, &options.limits), messages))
    })
}

/// The same for a file with digital modules.
pub(crate) fn load_modules(
    path: &Path,
    text: String,
    defines: Vec<(String, String)>,
    context: &LoadContext,
) -> Result<Compiled<Library>, Messages> {
    let key = Key { path: path.to_owned(), text, defines, limits: context.limits.models };
    context.models.modules.load(key, context, |name, text, files, options| {
        // The messages wait for the texts, which the netlist shows in any case.
        let parse = if is_system(name) { Library::parse_system } else { Library::parse };
        parse(name, text, files, options).map(|library| (library, Messages::default()))
    })
}

/// The same for a file with modules of Verilog-AMS. The contents are `None` if the compiler for
/// Verilog-A reads all of it.
pub(crate) fn load_mixed(
    path: &Path,
    text: String,
    defines: Vec<(String, String)>,
    context: &LoadContext,
) -> Result<Option<Arc<Library>>, Messages> {
    let key = Key { path: path.to_owned(), text, defines, limits: context.limits.models };
    let loaded = context.models.mixed.load(key, context, |name, text, files, options| {
        let library = Library::parse_mixed(name, text, files, options)?;
        Ok((library.map(Arc::new), Messages::default()))
    });
    loaded.map(|loaded| (*loaded.contents).clone())
}

impl<T> Kept<T> {
    fn load(
        &self,
        key: Key,
        context: &LoadContext,
        compile: impl FnOnce(
            &str,
            &str,
            &dyn SourceFiles,
            &Options,
        ) -> Result<(T, Messages), Box<Failure>>,
    ) -> Result<Compiled<T>, Messages> {
        let files = &*context.files;
        let is_same = |(path, text): &Found| text_of(files, path).as_ref() == Ok(text);
        let cache = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let known = cache().iter().find(|known| known.key == key).cloned();
        if let Some(known) = known.filter(|known| known.included.iter().all(is_same)) {
            let mut cache = cache();
            if let Some(at) = cache.iter().position(|one| one.key == known.key) {
                cache[at..].rotate_left(1);
            }
            return Ok(known);
        }
        let included = Included { files, given: Mutex::default() };
        let options = Options { defines: key.defines.clone(), limits: key.limits };
        let name = key.path.display().to_string();
        let (contents, messages) = compile(&name, &key.text, &included, &options)
            .map_err(|failure| Messages::new(&failure.problems, &failure.sources))?;
        let included = included.given.into_inner().unwrap_or_else(PoisonError::into_inner);
        let compiled = Compiled { key, included, contents: Arc::new(contents), messages };
        let mut cache = cache();
        cache.retain(|known| known.key != compiled.key);
        if cache.len() >= KEPT {
            cache.remove(0);
        }
        cache.push(compiled.clone());
        Ok(compiled)
    }
}

/// The files that modules read with `$readmemh`, beside the file that names them.
#[derive(Debug)]
pub(crate) struct DataFiles<'a> {
    files: &'a dyn NetlistFiles,
    /// The bytes that may still be read.
    rest: &'a Cell<usize>,
}

impl<'a> DataFiles<'a> {
    pub(crate) fn new(files: &'a dyn NetlistFiles, rest: &'a Cell<usize>) -> Self {
        Self { files, rest }
    }
}

impl SourceFiles for DataFiles<'_> {
    fn read(&self, path: &str, from: &str) -> Result<Option<IncludedFile>, String> {
        let folder = Path::new(from).parent().unwrap_or(Path::new(""));
        let path = folder.join(path);
        let Some(text) = text_of(self.files, &path)? else { return Ok(None) };
        let rest = self.rest.get().checked_sub(text.len());
        self.rest.set(rest.ok_or("the modules of the netlist read too much from files")?);
        Ok(Some(IncludedFile { name: path.display().to_string(), text }))
    }
}
