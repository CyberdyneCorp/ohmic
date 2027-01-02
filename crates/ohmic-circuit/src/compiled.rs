//! Compiled models of ngspice: the `.osdi` files of `osdi` and `pre_osdi`.
//!
//! They are machine code, and nothing here opens them. In the place of `psp103.osdi` comes its
//! Verilog-A source `psp103.va`, if it is beside the file or in a folder `verilog-a` of the kit.
//! This is the only place with that rule.

use std::fmt;
use std::path::{Component, Path, PathBuf};

use crate::context::{LoadContext, NetlistFiles, with_variables};

/// How many folders above that of a compiled model may have the one with its source.
const LEVELS: usize = 4;
/// The folder with the sources of a kit. Each model may have a folder of its own in it.
const SOURCES: &str = "verilog-a";
const HELP: &str = "give the Verilog-A source of the model with `.hdl \"file.va\"`";

/// Why no Verilog-A source takes the place of a compiled model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoSource {
    /// What is wrong, in one sentence.
    pub message: String,
    /// What to do about it, and the places that were searched.
    pub help: String,
}

impl fmt::Display for NoSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}; {}", self.message, self.help)
    }
}

/// The names of the files in the arguments of `osdi` or `pre_osdi`, as written.
#[must_use]
pub fn compiled_models(arguments: &str) -> Vec<String> {
    command_words(arguments.split(';').next().unwrap_or_default(), &[])
}

/// What follows `osdi` or `pre_osdi` in a line of a script, if it is such a command.
pub(crate) fn arguments_of(line: &str) -> Option<&str> {
    let line = line.trim();
    let (command, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let is_own = ["osdi", "pre_osdi"].iter().any(|own| command.eq_ignore_ascii_case(own));
    is_own.then_some(rest)
}

/// The Verilog-A source of the compiled model that a command calls `name`. A relative name
/// starts in one of `folders`. The first that has the compiled file counts, or else the first
/// with a source.
pub fn source_of(
    name: &str,
    folders: &[PathBuf],
    context: &LoadContext,
) -> Result<PathBuf, NoSource> {
    let fail = |message: String, help: String| Err(NoSource { message, help });
    let path = match expanded(name, context) {
        Ok(path) => path,
        Err(variable) => {
            return fail(
                format!(
                    "the compiled model `{name}` is not loaded, and its Verilog-A source is not \
                     known: there is no environment variable `{variable}`"
                ),
                HELP.to_owned(),
            );
        }
    };
    let files = &*context.files;
    let mut places: Vec<PathBuf> = Vec::new();
    for place in folders.iter().map(|folder| folder.join(&path)) {
        if !places.contains(&place) {
            places.push(place);
        }
    }
    places.sort_by_key(|place| files.locate(place).is_err());
    for place in &places {
        match &sources_around(place, files)[..] {
            [] => {}
            [source] => return Ok(source.clone()),
            several => {
                let shown: Vec<String> = several.iter().map(quoted).collect();
                return fail(
                    format!(
                        "{} Verilog-A sources fit the compiled model `{name}`, so none is read: {}",
                        several.len(),
                        shown.join(", ")
                    ),
                    "name the right one with `.hdl \"file.va\"`".to_owned(),
                );
            }
        }
    }
    let source = source_name(&path).unwrap_or_default();
    let searched: Vec<String> =
        places.iter().filter_map(|place| place.parent()).map(quoted).collect();
    fail(
        format!(
            "the compiled model `{name}` is not loaded, and its Verilog-A source `{}` was not found",
            source.display()
        ),
        format!(
            "searched {}, and the folder `{SOURCES}` there and in the {LEVELS} folders above; {HELP}",
            searched.join(" and ")
        ),
    )
}

/// The name of the source of a compiled model, without its folder.
pub(crate) fn source_name(compiled: &Path) -> Option<PathBuf> {
    compiled.with_extension("va").file_name().map(PathBuf::from)
}

/// The path with the values of its variables, or the name of one that has none. Scripts write
/// them as `$KIT`, or `{$KIT}` to end the name, and `~` for the home folder.
fn expanded(name: &str, context: &LoadContext) -> Result<PathBuf, String> {
    let name = match name.strip_prefix("~/") {
        Some(rest) => format!("$HOME/{rest}"),
        None => name.replace("{$", "${"),
    };
    with_variables(&name, &context.variable).map(PathBuf::from)
}

/// Every source that fits the compiled model at `place`, the nearest first.
fn sources_around(place: &Path, files: &dyn NetlistFiles) -> Vec<PathBuf> {
    let found = sources_near(place, files);
    if !found.is_empty() {
        return found;
    }
    // The name beside the netlist may be a link into the kit.
    match files.locate(place) {
        Ok(target) if target != place => sources_near(&target, files),
        _ => found,
    }
}

fn sources_near(place: &Path, files: &dyn NetlistFiles) -> Vec<PathBuf> {
    let (Some(name), Some(folder)) = (source_name(place), place.parent()) else {
        return Vec::new();
    };
    let mut folders = vec![folder.to_owned()];
    let mut above = Some(folder.to_owned());
    for _ in 0..=LEVELS {
        let Some(folder) = above else { break };
        let sources = folder.join(SOURCES);
        let inner = files.folders_in(&sources);
        folders.push(sources);
        folders.extend(inner);
        above = parent(&folder);
    }
    let (mut found, mut known) = (Vec::new(), Vec::new());
    for path in folders.iter().map(|folder| folder.join(&name)) {
        // Two paths can lead to one file.
        if let Ok(identity) = files.locate(&path)
            && !known.contains(&identity)
        {
            known.push(identity);
            found.push(path);
        }
    }
    found
}

/// The folder above, also of a relative path that has come to its start.
fn parent(folder: &Path) -> Option<PathBuf> {
    match folder.components().next_back() {
        Some(Component::Normal(_)) => folder.parent().map(Path::to_owned),
        Some(Component::RootDir | Component::Prefix(_)) => None,
        Some(Component::CurDir | Component::ParentDir) | None => Some(folder.join("..")),
    }
}

fn quoted(path: impl AsRef<Path>) -> String {
    let path = path.as_ref();
    let path = if path.as_os_str().is_empty() { Path::new(".") } else { path };
    format!("`{}`", path.display())
}

/// The words of a command of ngspice up to a comment, which starts with a lone `$`. Quotes hold
/// a word with spaces together. Each of `marks` is a word of its own.
#[must_use]
pub fn command_words(text: &str, marks: &[char]) -> Vec<String> {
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

/// What the text of a Verilog-A file says about its modules.
pub(crate) struct Modules {
    /// Their names in lower case.
    pub(crate) names: Vec<String>,
    /// Whether there may be others, whose names come from a macro or another file.
    pub(crate) may_have_more: bool,
}

/// Looks for the modules of a Verilog-A file without compiling it.
pub(crate) fn modules_of(text: &str) -> Modules {
    let is_part = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let (mut names, mut may_have_more) = (Vec::new(), false);
    for code in without_comments(text).lines() {
        for (at, word) in code.match_indices("module") {
            let (before, rest) = (&code[..at], &code[at + word.len()..]);
            let is_word = before.strip_suffix("macro").unwrap_or(before);
            if is_word.ends_with(is_part) || !rest.starts_with(char::is_whitespace) {
                continue;
            }
            let rest = rest.trim_start();
            may_have_more |= rest.starts_with('`');
            let name = rest.split(|c| !is_part(c)).next().unwrap_or_default();
            names.extend((!name.is_empty()).then(|| name.to_ascii_lowercase()));
        }
    }
    may_have_more |= names.is_empty();
    Modules { names, may_have_more }
}

/// The text of a Verilog-A file without its comments and strings.
fn without_comments(text: &str) -> String {
    let (mut code, mut rest) = (String::with_capacity(text.len()), text);
    while let Some(at) = rest.find(['/', '"']) {
        code.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = if rest.starts_with("//") {
            rest.find('\n')
        } else if let Some(comment) = rest.strip_prefix("/*") {
            comment.find("*/").map(|end| end + 4)
        } else if let Some(string) = rest.strip_prefix('"') {
            string.find(['"', '\n']).map(|end| end + 2)
        } else {
            code.push('/');
            Some(1)
        };
        rest = &rest[end.unwrap_or(rest.len())..];
    }
    code + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_have_quotes_and_comments_as_in_ngspice() {
        for (text, expected) in [
            ("a.osdi", &["a.osdi"][..]),
            ("'$KIT/a.osdi'  b.osdi", &["$KIT/a.osdi", "b.osdi"]),
            ("'my kit/a.osdi' $ comment", &["my kit/a.osdi"]),
            ("a.osdi ; b.osdi", &["a.osdi"]),
            ("", &[]),
        ] {
            assert_eq!(compiled_models(text), expected, "{text}");
        }
    }

    #[test]
    fn relative_folders_have_folders_above() {
        for (folder, above) in [
            ("a/b", Some("a")),
            ("a", Some("")),
            ("", Some("..")),
            ("..", Some("../..")),
            ("a/..", Some("a/../..")),
            ("/", None),
        ] {
            assert_eq!(parent(Path::new(folder)), above.map(PathBuf::from), "{folder}");
        }
    }

    #[test]
    fn modules_are_found_without_a_compiler() {
        let text = "// module none\n(* x = 1 *) module One(a);\nendmodule\n  macromodule two;";
        let found = modules_of(text);
        assert_eq!((found.names, found.may_have_more), (vec!["one".into(), "two".into()], false));
        let text = "/* module old(a);\n*/ (* desc=\"1/2 /* of\" *) module new(a); // \"\nmodule x;";
        assert_eq!(modules_of(text).names, ["new", "x"]);
        for text in ["`include \"body.va\"", "module `NAME(a, b);", "module a; module `B;"] {
            assert!(modules_of(text).may_have_more, "{text}");
        }
    }
}
