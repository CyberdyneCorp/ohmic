//! What the documentation says of commands is true: they and their options exist, those with files of the repository
//! or of the page run, and so do the codes of messages, the examples and the tasks of `just` that the text names. The
//! layers of the crates in the plan are true, too.
#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Options of other programs that the pages name: ngspice and `tools/compare_openroad.py`.
const OTHER_OPTIONS: [&str; 3] = ["--enable-cider", "--enable-pss", "--power-up"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every file with this ending below a folder.
fn files(folder: &Path, ending: &str) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    let (folders, files): (Vec<PathBuf>, Vec<PathBuf>) = entries.partition(|path| path.is_dir());
    let own = files.into_iter().filter(|path| path.extension().is_some_and(|end| end == ending));
    own.chain(folders.iter().flat_map(|folder| self::files(folder, ending))).collect()
}

/// The pages for users, by their path in the repository.
fn pages() -> BTreeMap<String, String> {
    let folders = ["guide", "library", "tutorial"].map(|name| root().join("docs").join(name));
    let pages = folders.iter().flat_map(|folder| files(folder, "md"));
    let pages = pages.chain([root().join("README.md")]);
    let named = pages.map(|path| {
        let name = path.strip_prefix(root()).unwrap().to_str().unwrap().to_owned();
        (name, std::fs::read_to_string(path).unwrap())
    });
    named.collect()
}

/// A block of code, or a few words of code in a line.
struct Code<'a> {
    /// What stands behind the fence, such as `sh` or `text file=a.spec`.
    kind: &'a str,
    text: &'a str,
}

/// The code of a page, in its order.
fn code(page: &str) -> Vec<Code<'_>> {
    let mut found = Vec::new();
    for (index, part) in page.split("```").enumerate() {
        if index % 2 == 1 {
            let (kind, text) = part.split_once('\n').unwrap();
            found.push(Code { kind, text });
        } else {
            let words = part.split('`').skip(1).step_by(2);
            found.extend(words.map(|text| Code { kind: "", text }));
        }
    }
    found
}

/// The commands of a piece of code, without comments and variables before them. One can go on in the next line.
fn commands(code: &Code<'_>) -> Vec<String> {
    if !matches!(code.kind, "" | "sh" | "text") {
        return Vec::new();
    }
    let text = code.text.replace("\\\n", " ");
    let lines = text.lines().map(|line| line.split("  #").next().unwrap_or_default().trim());
    lines.filter(|line| line.starts_with("ohmic ")).map(str::to_owned).collect()
}

/// The words of a command. Quotes of both sorts hold words together.
fn words(command: &str) -> Vec<String> {
    let (mut words, mut quote) = (vec![String::new()], None);
    for letter in command.chars() {
        match (letter, quote) {
            ('"' | '\'', None) => quote = Some(letter),
            (_, Some(open)) if open == letter => quote = None,
            (' ', None) => words.push(String::new()),
            _ => words.last_mut().unwrap().push(letter),
        }
    }
    words.retain(|word| !word.is_empty());
    words
}

fn ohmic(folder: &Path, arguments: &[String]) -> (i32, String, String) {
    let mut program = Command::new(env!("CARGO_BIN_EXE_ohmic"));
    let output = program.current_dir(folder).args(arguments).output().unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (output.status.code().unwrap(), text(&output.stdout), text(&output.stderr))
}

/// The options that a command lists in its help, as `-o` and `--output`.
fn options(arguments: &[&str]) -> BTreeSet<String> {
    let arguments: Vec<String> = arguments.iter().map(|word| (*word).to_owned()).collect();
    let (_, help, _) = ohmic(&root(), &[arguments, vec!["--help".to_owned()]].concat());
    let lines = help.lines().map(str::trim).filter(|line| line.starts_with('-'));
    let names =
        lines.flat_map(|line| line.split([' ', ',']).take_while(|word| !word.contains('<')));
    names.filter(|word| word.starts_with('-')).map(str::to_owned).collect()
}

/// Each command with its options.
fn all_options() -> BTreeMap<String, BTreeSet<String>> {
    let (_, help, _) = ohmic(&root(), &["--help".to_owned()]);
    let (_, list) = help.split_once("Commands:\n").unwrap();
    let names = list.lines().map_while(|line| line.split_whitespace().next());
    names.map(|name| (name.to_owned(), options(&[name]))).collect()
}

fn is_option(word: &str) -> bool {
    let name = word.trim_start_matches('-');
    word.starts_with('-') && name.starts_with(|letter: char| letter.is_ascii_alphabetic())
}

fn assert_none(wrong: &BTreeSet<String>) {
    assert!(wrong.is_empty(), "{}", wrong.iter().cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn commands_and_options_of_the_documentation_exist() {
    let known = all_options();
    let any: BTreeSet<&str> = known.values().flatten().map(String::as_str).collect();
    let (mut wrong, mut count) = (BTreeSet::new(), 0);
    for (page, text) in &pages() {
        for code in code(text) {
            for command in commands(&code) {
                let words = words(&command);
                let name = words[1].as_str();
                count += 1;
                let Some(options) = known.get(name) else {
                    if !name.starts_with('<') {
                        wrong.insert(format!("{page}: `{command}`: there is no such command"));
                    }
                    continue;
                };
                let given = words[2..].iter().filter(|word| is_option(word));
                for option in given.filter(|option| !options.contains(*option)) {
                    wrong.insert(format!("{page}: `{command}`: there is no {option}"));
                }
            }
            // An option by itself in a line of text, perhaps with a value behind it.
            let first = code.text.split([' ', '=']).next().unwrap_or_default();
            let is_ours = any.contains(first) || OTHER_OPTIONS.contains(&first);
            if code.kind.is_empty() && first.starts_with("--") && is_option(first) {
                count += 1;
                if !is_ours {
                    wrong.insert(format!("{page}: there is no option `{first}`"));
                }
            }
        }
    }
    assert_none(&wrong);
    assert!(count > 100, "only {count} commands and options found");
}

#[test]
fn the_guide_names_every_option() {
    let guide: String =
        pages().into_iter().filter(|page| page.0.contains("guide")).map(|page| page.1).collect();
    let mut wrong = BTreeSet::new();
    for (command, options) in all_options() {
        for option in
            options.iter().filter(|option| option.starts_with("--") && *option != "--help")
        {
            if !guide.contains(option.as_str()) {
                wrong.insert(format!("ohmic {command} {option}"));
            }
        }
    }
    assert_none(&wrong);
}

/// The codes in a text, such as `E0202`.
fn codes(text: &str) -> BTreeSet<&str> {
    let words = text.split(|letter: char| !letter.is_ascii_alphanumeric());
    let is_code = |word: &&str| {
        word.len() == 5
            && word.starts_with(['E', 'W'])
            && word[1..].bytes().all(|b| b.is_ascii_digit())
    };
    words.filter(is_code).collect()
}

#[test]
fn codes_examples_and_tasks_of_the_documentation_exist() {
    let sources = files(&root().join("crates"), "rs");
    let sources =
        sources.iter().filter(|path| path.components().any(|part| part.as_os_str() == "src"));
    let sources: String = sources.map(|path| std::fs::read_to_string(path).unwrap()).collect();
    let known = codes(&sources);
    let justfile = std::fs::read_to_string(root().join("justfile")).unwrap();
    let tasks: BTreeSet<&str> = justfile
        .lines()
        .filter(|line| line.contains(':') && !line.starts_with(['#', ' ', '@']))
        .filter_map(|line| line.split([' ', ':']).next())
        .collect();
    let (mut wrong, mut count) = (BTreeSet::new(), 0);
    for (page, text) in &pages() {
        for code in codes(text) {
            count += 1;
            if !known.contains(code) {
                wrong.insert(format!("{page}: there is no message {code}"));
            }
        }
        for code in code(text) {
            for word in code.text.split([' ', '\n', '"', '(', ')', ',']) {
                let is_path = ["examples/", "tools/", "crates/", "docs/"]
                    .iter()
                    .any(|top| word.starts_with(top));
                let has_gap = word.contains(['*', '<', '$', '{']);
                if is_path && !has_gap {
                    count += 1;
                    if !root().join(word.trim_end_matches(['.', ':', ';'])).exists() {
                        wrong.insert(format!("{page}: there is no {word}"));
                    }
                }
            }
            let is_shell =
                code.kind == "sh" || code.kind.is_empty() && code.text.starts_with("just ");
            for line in code.text.lines().filter(|_| is_shell) {
                let mut words = line.split_whitespace().skip_while(|word| *word != "just");
                if let (Some(_), Some(task)) = (words.next(), words.next()) {
                    count += 1;
                    if !tasks.contains(task) {
                        wrong.insert(format!("{page}: there is no `just {task}`"));
                    }
                }
            }
        }
    }
    assert_none(&wrong);
    assert!(count > 50, "only {count} names found");
}

/// Copies a folder with everything in it.
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Writes the blocks `file=` of a page, and the netlists with `<!-- saved as NAME -->` below them.
fn write_files(page: &str, folder: &Path) {
    let mut deck = "";
    for (index, part) in page.split("```").enumerate() {
        if index % 2 == 0 {
            if let Some((_, rest)) = part.split_once("<!-- saved as ") {
                std::fs::write(folder.join(rest.split_once(" -->").unwrap().0), deck).unwrap();
            }
            continue;
        }
        let (first, content) = part.split_once('\n').unwrap();
        deck = content;
        if let Some((_, name)) = first.split_once(" file=") {
            std::fs::write(folder.join(name), content).unwrap();
        }
    }
}

/// Whether a command can run here: it needs no terminal, no GPU, and only files that there are.
fn can_run(words: &[String], folder: &Path) -> bool {
    let is_open = matches!(words[1].as_str(), "tui" | "plot" | "serve");
    let has_gap =
        words.iter().any(|word| word.contains(['<', '$', '%', '[']) && !word.contains('='));
    let inputs = words.windows(2).skip(1).filter(|pair| !pair[0].starts_with('-'));
    let endings = [".cir", ".spec", ".char", ".ibs", ".gds", ".spice", ".kicad_sch", ".lib"];
    let mut inputs = inputs.filter(|pair| endings.iter().any(|end| pair[1].ends_with(end)));
    let mut count = 0;
    let has_files = inputs.all(|pair| {
        count += 1;
        folder.join(&pair[1]).exists()
    });
    !is_open && !has_gap && has_files && count > 0
}

/// Commands that stand in blocks of the guide. What they print is compared by the tests of each subject.
#[test]
fn commands_of_the_documentation_run() {
    let (mut wrong, mut count) = (BTreeSet::new(), 0);
    for (page, text) in pages().iter().filter(|(page, _)| !page.contains("tutorial")) {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("commands").join(page);
        let _ = std::fs::remove_dir_all(&folder);
        copy(&root().join("examples"), &folder.join("examples"));
        write_files(text, &folder);
        for command in code(text).iter().filter(|code| !code.kind.is_empty()).flat_map(commands) {
            let words = words(&command);
            if !can_run(&words, &folder) {
                continue;
            }
            count += 1;
            let (code, _, messages) = ohmic(&folder, &words[1..]);
            // 3 is an answer, too: a limit that is missed, or files that differ.
            if code != 0 && code != 3 {
                wrong.insert(format!("{page}: `{command}` ends with {code}: {messages}"));
            }
        }
    }
    assert_none(&wrong);
    assert!(count >= 20, "only {count} commands run");
}

/// The crates of Ohmic that a crate needs to run, and not only for its tests.
fn needs(name: &str) -> Vec<String> {
    let manifest =
        std::fs::read_to_string(root().join("crates").join(name).join("Cargo.toml")).unwrap();
    let sections = manifest
        .split("\n[")
        .filter(|section| section.contains("dependencies") && !section.starts_with("dev-"));
    let lines = sections.flat_map(str::lines).filter(|line| line.starts_with("ohmic-"));
    lines.map(|line| line.split(['.', ' ', '=']).next().unwrap().to_owned()).collect()
}

#[test]
fn crates_stand_in_the_plan_above_what_they_need() {
    let plan = std::fs::read_to_string(root().join("docs/plan.md")).unwrap();
    let (_, table) = plan.split_once("| Layer | Crate | Owns |").unwrap();
    let rows = table.lines().skip(2).take_while(|line| line.starts_with('|'));
    let layers: BTreeMap<&str, u32> = rows
        .map(|row| {
            let mut cells = row.split('|').skip(1).map(str::trim);
            let layer = cells.next().unwrap().parse().unwrap();
            (cells.next().unwrap().trim_matches('`'), layer)
        })
        .collect();
    for entry in std::fs::read_dir(root().join("crates")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        for needed in needs(&name) {
            assert!(layers[needed.as_str()] < layers[name.as_str()], "{name} needs {needed}");
        }
    }
}
