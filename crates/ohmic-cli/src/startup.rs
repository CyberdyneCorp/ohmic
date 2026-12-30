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
    let statements = language.add.clone();
    let mut context =
        LoadContext { dialect: language.dialect, variable, statements, ..LoadContext::default() };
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
        // How many blocks such as `if` are open. Whether they run is not known here.
        let mut depth = 0_usize;
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with(['*', '#', '$', ';']) {
                continue;
            }
            for (index, line) in line.split(';').map(str::trim).enumerate() {
                let (command, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
                let command = command.to_ascii_lowercase();
                // Behind a `;` is another command or, in the file of SkyWater, a comment.
                if index > 0 && !(rest.contains('=') && matches!(&command[..], "set" | "setcs")) {
                    continue;
                }
                match command.as_str() {
                    "if" | "while" | "dowhile" | "repeat" | "foreach" => {
                        depth += 1;
                        startup.unread.insert(format!("{command} ... end"));
                    }
                    "end" => depth = depth.saturating_sub(1),
                    _ if depth > 0 => {}
                    _ => startup.command(&command, rest, folder, variable),
                }
            }
        }
        startup
    }

    fn command(
        &mut self,
        command: &str,
        rest: &str,
        folder: &Path,
        variable: &dyn Fn(&str) -> Option<String>,
    ) {
        match command {
            "set" | "setcs" => self.set(rest, folder, variable),
            "unset" if rest.eq_ignore_ascii_case("ngbehavior") => self.dialect = None,
            "unset" if rest.eq_ignore_ascii_case("sourcepath") => self.folders.clear(),
            "osdi" | "pre_osdi" => {
                let models = self.paths(&words(rest, &[]), folder, variable);
                self.models.extend(models);
            }
            "option" | "options" => rest.split_whitespace().for_each(|word| {
                let name = word.split('=').next().unwrap_or_default();
                self.leave_out(name, &format!("option {name}"));
            }),
            _ => self.leave_out(command, command),
        }
    }

    fn leave_out(&mut self, name: &str, written: &str) {
        let is_harmless = HARMLESS.contains(&name);
        let list = if is_harmless { &mut self.harmless } else { &mut self.unread };
        list.insert(written.to_owned());
    }

    /// `set name=value other=(first second) switch`.
    fn set(&mut self, text: &str, folder: &Path, variable: &dyn Fn(&str) -> Option<String>) {
        let mut words = words(text, &['=', '(', ')']).into_iter().peekable();
        while let Some(name) = words.next() {
            let mut values = Vec::new();
            if words.next_if(|word| word == "=").is_some() {
                match words.next() {
                    Some(open) if open == "(" => {
                        values.extend(words.by_ref().take_while(|word| word != ")"));
                    }
                    value => values.extend(value),
                }
            }
            self.assign(&name.to_ascii_lowercase(), &values, folder, variable);
        }
    }

    fn assign(
        &mut self,
        name: &str,
        values: &[String],
        folder: &Path,
        variable: &dyn Fn(&str) -> Option<String>,
    ) {
        match name {
            "ngbehavior" => {
                let value = values.join(" ");
                match Dialect::from_behavior(&value) {
                    Some(dialect) => self.dialect = Some(dialect),
                    None => self.notes.push(format!(
                        "`{NAME}` asks for the behavior `{value}`, which has no dialect here"
                    )),
                }
            }
            "sourcepath" => {
                let mut folders = Vec::new();
                for path in self.paths(values, folder, variable) {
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
        words: &[String],
        folder: &Path,
        variable: &dyn Fn(&str) -> Option<String>,
    ) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for word in words {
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

/// The words of a command up to a comment, which starts with a lone `$`. Quotes hold a word with
/// spaces together. Each of `marks` is a word of its own.
fn words(text: &str, marks: &[char]) -> Vec<String> {
    let mut found = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    for letter in text.chars().chain([' ']) {
        let is_mark = marks.contains(&letter);
        if quote.is_some() || !(is_mark || letter.is_whitespace()) {
            match quote {
                Some(open) if open == letter => quote = None,
                None if matches!(letter, '"' | '\'') => quote = Some(letter),
                _ => word.push(letter),
            }
            continue;
        }
        match std::mem::take(&mut word) {
            comment if comment == "$" => break,
            full if !full.is_empty() => found.push(full),
            _ => {}
        }
        if is_mark {
            found.push(letter.to_string());
        }
    }
    found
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
    fn lines_are_read_as_ngspice_reads_them() {
        // Measured with a power of a negative number, which `hsa` changes.
        for text in [
            "set ngbehavior=hsa num_threads=4",
            "SET NGBEHAVIOR=HSA",
            "set ngbehavior=\"hsa\" $ comment",
            "set num_threads=4 ; set ngbehavior=hsa ; set other things",
        ] {
            let found = read(text);
            assert_eq!(found.dialect, Some(Dialect::NgspiceHs), "{text}");
            assert!(found.notes.is_empty() && found.unread.is_empty(), "{found:?}");
        }
        let found = read("set sourcepath = ( \"/my kit/a\" 'b c' $sourcepath ) $ comment");
        assert_eq!(found.folders, ["/my kit/a", "/home/b c"].map(PathBuf::from));
        assert!(found.notes.is_empty(), "{:?}", found.notes);
        assert_eq!(read("set ngbehavior=hsa\nunset ngbehavior").dialect, None);
        // Nobody knows here whether a condition holds.
        let found = read("if $?x\nset ngbehavior=lt\nend\nset ngbehavior=ps");
        assert_eq!(found.dialect, Some(Dialect::Pspice));
        assert_eq!(found.unread, BTreeSet::from(["if ... end".to_owned()]));
        assert_eq!(read("if 0\nset ngbehavior=lt\nend").dialect, None);
    }

    #[test]
    fn what_has_no_effect_is_named() {
        let found = read("set num_threads=8\noption klu tnom=30\ncodemodel x.cm\nset skywaterpdk");
        let names = |list: &BTreeSet<String>| list.iter().cloned().collect::<Vec<_>>();
        assert_eq!(names(&found.harmless), ["option klu", "set num_threads", "set skywaterpdk"]);
        assert_eq!(names(&found.unread), ["codemodel", "option tnom"]);
    }
}
