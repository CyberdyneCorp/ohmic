//! The file `.spiceinit`, with which ngspice begins. Design kits have one that says where their
//! models are, and netlists for other programs often have their dialect there and nowhere else.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ohmic_base::Dialect;
use ohmic_session::{LoadContext, decode};

use crate::args::Language;
use crate::console::Console;
use crate::failure::Failure;

const NAME: &str = ".spiceinit";

/// Settings that change no result here, such as how fast a file is read.
const HARMLESS: [&str; 12] = [
    "skywaterpdk",
    "ng_nomodcheck",
    "num_threads",
    "noinit",
    "klu",
    "sparse",
    "nobreak",
    "noaskquit",
    "nomoremode",
    "x11lineararcs",
    "xbrushwidth",
    "filetype",
];

/// How many folders above that of a compiled model may have the one with its source.
const LEVELS: usize = 4;

/// What the file asks for.
#[derive(Debug, Default, PartialEq, Eq)]
struct Startup {
    dialect: Option<Dialect>,
    /// Where files are looked for that are not beside the netlist: `sourcepath`.
    folders: Vec<PathBuf>,
    /// Compiled models: `osdi`.
    models: Vec<PathBuf>,
    /// Settings and commands without an effect, and those that would have one.
    harmless: BTreeSet<String>,
    unread: BTreeSet<String>,
    /// What to tell the user besides.
    notes: Vec<String>,
}

/// How to read the netlist at `deck`, or one on standard input.
pub(crate) fn context(
    language: &Language,
    deck: Option<&Path>,
    console: &Console,
) -> Result<LoadContext, Failure> {
    let variable = |name: &str| std::env::var(name).ok();
    let mut context = LoadContext { dialect: language.dialect, variable, ..LoadContext::default() };
    let beside = deck.map(|deck| deck.parent().unwrap_or(Path::new("")).join(NAME));
    let (path, text) = match (&language.spiceinit, beside) {
        (Some(path), _) => {
            let text = std::fs::read(path).map_err(|error| {
                Failure::usage(format!("cannot read `{}`: {error}", path.display()))
            })?;
            (path.clone(), text)
        }
        (None, Some(path)) => match std::fs::read(&path) {
            Ok(text) => (path, text),
            Err(_) => return Ok(context),
        },
        (None, None) => return Ok(context),
    };
    let folder = std::path::absolute(&path).unwrap_or(path);
    let folder = folder.parent().unwrap_or(Path::new("")).to_owned();
    let startup = Startup::read(&decode(text), &folder, &variable);
    startup.apply(&mut context, console);
    Ok(context)
}

impl Startup {
    /// Reads the commands of a file in `folder`, whose names in `$` are variables.
    fn read(text: &str, folder: &Path, variable: &dyn Fn(&str) -> Option<String>) -> Self {
        let mut startup = Self::default();
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with(['*', '#', '$', ';']) {
                continue;
            }
            let line = line.split([';']).next().unwrap_or_default().trim();
            let (command, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            match command {
                "set" | "setcs" => startup.set(rest, folder, variable),
                "osdi" | "pre_osdi" => {
                    for path in startup.paths(rest, folder, variable) {
                        startup.models.push(path);
                    }
                }
                "option" | "options" => rest.split_whitespace().for_each(|word| {
                    let name = word.split('=').next().unwrap_or_default();
                    startup.leave_out(name, &format!("option {name}"));
                }),
                _ => startup.leave_out(command, command),
            }
        }
        startup
    }

    fn leave_out(&mut self, name: &str, written: &str) {
        let is_harmless = HARMLESS.contains(&name);
        let list = if is_harmless { &mut self.harmless } else { &mut self.unread };
        list.insert(written.to_owned());
    }

    /// `set name=value`.
    fn set(&mut self, text: &str, folder: &Path, variable: &dyn Fn(&str) -> Option<String>) {
        let (name, value) = text.split_once('=').unwrap_or((text, ""));
        let (name, value) = (name.trim(), value.trim());
        match name {
            "ngbehavior" => {
                let value = value.split('$').next().unwrap_or_default().trim();
                let value = value.trim_matches(['"', '\'']);
                match Dialect::from_behavior(value) {
                    Some(dialect) => self.dialect = Some(dialect),
                    None => self.notes.push(format!(
                        "`{NAME}` asks for the behavior `{value}`, which has no dialect here"
                    )),
                }
            }
            "sourcepath" => {
                let list = value.trim_start_matches('(').trim_end_matches(')');
                let mut folders = Vec::new();
                for path in self.paths(list, folder, variable) {
                    if path.ends_with("$sourcepath") {
                        folders.append(&mut self.folders);
                    } else {
                        folders.push(path);
                    }
                }
                self.folders = folders;
            }
            _ => self.leave_out(name, &format!("set {name}")),
        }
    }

    /// The paths in a list, relative to `folder`. Those with an unknown variable are left out.
    fn paths(
        &mut self,
        text: &str,
        folder: &Path,
        variable: &dyn Fn(&str) -> Option<String>,
    ) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for word in text.split_whitespace() {
            let word = word.trim_matches(['"', '\'']);
            let known = |name: &str| {
                if name == "sourcepath" { Some("$sourcepath".to_owned()) } else { variable(name) }
            };
            match ohmic_session::with_variables(word, &known) {
                Ok(path) => found.push(folder.join(path)),
                Err(name) => self.notes.push(format!(
                    "`{NAME}` names `{word}`, but there is no environment variable `{name}`"
                )),
            }
        }
        found
    }

    /// Puts the settings into `context`, and says what they do.
    fn apply(mut self, context: &mut LoadContext, console: &Console) {
        if context.dialect.is_none()
            && let Some(dialect) = self.dialect
        {
            context.usual_dialect = dialect;
            self.notes.push(format!(
                "`{NAME}` chooses the dialect `{dialect}`; `--dialect` or `.options dialect=` \
                 change it"
            ));
        }
        for compiled in std::mem::take(&mut self.models) {
            match source_of(&compiled) {
                Some(source) => context.models_at_hand.push(source),
                None => self.notes.push(format!(
                    "`{NAME}` loads the compiled model `{}`, which Ohmic does not run, and its \
                     Verilog-A source was not found; read that with `.hdl \"file.va\"`",
                    compiled.display()
                )),
            }
        }
        context.folders = std::mem::take(&mut self.folders);
        let quoted = |names: &BTreeSet<String>| {
            names.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ")
        };
        if !self.harmless.is_empty() {
            let names = quoted(&self.harmless);
            self.notes.push(format!("`{NAME}` has settings that change nothing here: {names}"));
        }
        if !self.unread.is_empty() {
            let names = quoted(&self.unread);
            self.notes.push(format!("`{NAME}` has commands that are not read here: {names}"));
        }
        self.notes.iter().for_each(|note| console.note(note));
    }
}

/// The Verilog-A file with the source of a compiled model: one beside it, or in a folder
/// `verilog-a` of one of the folders above, as in the kit of IHP.
fn source_of(compiled: &Path) -> Option<PathBuf> {
    let name = compiled.with_extension("va").file_name()?.to_owned();
    let folders = compiled.ancestors().skip(1).take(LEVELS + 1);
    folders.into_iter().find_map(|folder| {
        let sources = folder.join("verilog-a");
        let mut inner: Vec<PathBuf> = std::fs::read_dir(&sources)
            .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
            .unwrap_or_default();
        inner.sort();
        let folders = [folder.to_owned(), sources].into_iter().chain(inner);
        folders.map(|folder| folder.join(&name)).find(|path| path.is_file())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Startup {
        let variable = |name: &str| (name == "KIT").then(|| "/kit".to_owned());
        Startup::read(text, Path::new("/home"), &variable)
    }

    #[test]
    fn the_behavior_is_a_dialect() {
        let dialect = |text| read(text).dialect;
        assert_eq!(dialect("* set ngbehavior=lt\n\n"), None);
        assert_eq!(dialect("set ngbehavior=ltpsa\n"), Some(Dialect::Pspice));
        assert_eq!(dialect("  set ngbehavior = hsa ; for the PDK"), Some(Dialect::NgspiceHs));
        assert_eq!(read("set ngbehavior=xy").notes.len(), 1);
    }

    #[test]
    fn folders_and_models_can_have_variables() {
        let text = "setcs sourcepath = ( $sourcepath $KIT/models lib )\n\
                    set sourcepath = ( first $sourcepath )\n\
                    osdi '$KIT/a.osdi'\nosdi $NONE/b.osdi";
        let found = read(text);
        assert_eq!(found.folders, ["/home/first", "/kit/models", "/home/lib"].map(PathBuf::from));
        assert_eq!(found.models, [PathBuf::from("/kit/a.osdi")]);
        assert!(found.notes[0].contains("no environment variable `NONE`"), "{:?}", found.notes);
    }

    #[test]
    fn what_has_no_effect_is_named() {
        let found = read("set num_threads=8\noption klu tnom=30\ncodemodel x.cm\nset skywaterpdk");
        let names = |list: &BTreeSet<String>| list.iter().cloned().collect::<Vec<_>>();
        assert_eq!(names(&found.harmless), ["option klu", "set num_threads", "set skywaterpdk"]);
        assert_eq!(names(&found.unread), ["codemodel", "option tnom"]);
    }
}
