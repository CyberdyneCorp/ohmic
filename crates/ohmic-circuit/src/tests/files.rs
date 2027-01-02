use std::fs;
use std::sync::atomic::{AtomicU32, Ordering};

use super::*;

/// A folder that is removed at the end of the test.
pub(super) struct Folder(PathBuf);

impl Folder {
    pub(super) fn new(files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("ohmic-circuit-{}-{number}", std::process::id()));
        for (name, text) in files {
            let file = path.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        Self(path)
    }

    pub(super) fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn read(&self, main: &str) -> (Vec<String>, Vec<Diagnostic>, Vec<SourceFile>) {
        self.read_as(None, main)
    }

    pub(super) fn read_as(
        &self,
        dialect: Option<Dialect>,
        main: &str,
    ) -> (Vec<String>, Vec<Diagnostic>, Vec<SourceFile>) {
        let mut reports = Reports::default();
        let sources = source::read(
            self.0.join("main.cir"),
            format!("title\n{main}\n").into(),
            &[],
            &[],
            &LoadContext { dialect, ..LoadContext::default() },
            &mut reports,
        );
        let cards = sources.cards().map(|card| card.text().to_owned()).collect();
        (cards, reports.finish(), sources.files)
    }

    /// The codes, and the file and text each diagnostic marks.
    fn problems(&self, main: &str) -> Vec<(&'static str, String, String)> {
        let (_, diagnostics, files) = self.read(main);
        let show = |found: &Diagnostic| {
            let file = &files[found.span.source.0 as usize];
            let name = file.path.file_name().unwrap().to_string_lossy().into_owned();
            let marked = &file.text[found.span.start as usize..found.span.end as usize];
            (found.code, name, marked.to_owned())
        };
        diagnostics.iter().map(show).collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn includes_are_relative_to_their_file() {
    let folder = Folder::new(&[
        ("models/top.inc", "R1 a 0 1\n.include 'deep/With Space.inc'\nR3 a 0 1\n"),
        ("models/deep/With Space.inc", "* not a title\nR2 a 0 1\n.end\n"),
    ]);
    let (cards, diagnostics, files) =
        folder.read("R0 a 0 1\n.INCLUDE \"models/top.inc\" ; comment\nR4 a 0 1");
    assert_eq!(cards, ["R0 a 0 1", "R1 a 0 1", "R2 a 0 1", "R3 a 0 1", "R4 a 0 1"]);
    assert_eq!((diagnostics.len(), files.len()), (0, 3));
}

const LIBRARY: &str = "* corners\n.lib TT\n.param v=1\n.lib 'corners.lib' common\n.endl TT\n\
                       .lib ff\n.param v=2\n.endl\n.lib common\n.param c=3\n.endl\n";

#[test]
fn library_sections() {
    let folder = Folder::new(&[("corners.lib", LIBRARY)]);
    let (cards, diagnostics, _) = folder.read(".lib corners.lib tt");
    assert_eq!((cards.join("|"), diagnostics.len()), (".param v=1|.param c=3".to_owned(), 0));
    assert_eq!(folder.read(".lib \"corners.lib\" FF").0, [".param v=2"]);
    let unknown = ("E0403", "main.cir".to_owned(), "ss".to_owned());
    assert_eq!(folder.problems(".lib corners.lib ss"), [unknown]);
    // Reading the whole file would silently give none of its sections.
    let skipped = ("W0401", "corners.lib".to_owned(), ".lib TT".to_owned());
    assert_eq!(folder.problems(".include corners.lib"), [skipped]);
}

#[test]
fn sections_of_the_netlist_can_be_replaced() {
    let library = ".lib tt\n.param v=1\n.lib corners.lib shared\n.endl\n\
                   .lib ss\n.param v=2\n.lib corners.lib tt\n.endl\n\
                   .lib shared\n.param c=3\n.endl\n";
    let folder = Folder::new(&[("corners.lib", library), ("setup.inc", ".lib corners.lib TT\n")]);
    let load = |main: &str, sections: &[(&str, &str)]| {
        let owned = |(old, new): &(&str, &str)| ((*old).to_owned(), (*new).to_owned());
        let sections = sections.iter().map(owned).collect();
        let changes = Changes { sections, ..Changes::default() };
        let path = folder.path().join("main.cir");
        load_changed(path, format!("title\nR1 a 0 1\n{main}\n"), &[], &changes)
    };
    for main in [".lib corners.lib tt", ".include setup.inc"] {
        let plain = load(main, &[]).deck.unwrap();
        assert_eq!((plain.parameters["v"], plain.parameters["c"]), (1.0, 3.0));
        assert_eq!(plain.sections, ["tt"]);
        // The library reads its own section `tt` inside `ss`, which stays.
        let slow = load(main, &[("tt", "ss"), ("shared", "ss")]).deck.unwrap();
        assert_eq!((slow.parameters["v"], slow.parameters["c"]), (1.0, 3.0));
        assert_eq!(slow.sections, ["tt"]);
        let shared = load(main, &[("tt", "shared")]).deck.unwrap();
        assert_eq!(shared.parameters.get("v"), None);
    }
    let unknown = load(".lib corners.lib tt", &[("tt", "fs")]);
    assert_eq!(unknown.diagnostics[0].code, "E0403");
    assert!(unknown.diagnostics[0].message.ends_with("has no section `fs`"));
}

#[test]
fn malformed_libraries() {
    let folder = Folder::new(&[("open.lib", ".lib tt\n.param a=1\n"), ("stray.lib", ".endl\n")]);
    let codes = |main: &str| -> Vec<_> {
        folder.problems(main).into_iter().map(|(code, file, _)| (code, file)).collect()
    };
    assert_eq!(codes(".lib open.lib tt"), [("E0405", "open.lib".to_owned())]);
    assert_eq!(codes(".include stray.lib"), [("E0405", "stray.lib".to_owned())]);
    assert_eq!(codes(".include"), [("E0405", "main.cir".to_owned())]);
    assert_eq!(codes(".include a b"), [("E0405", "main.cir".to_owned())]);
}

#[test]
fn a_missing_file_is_reported_where_it_is_named() {
    let folder = Folder::new(&[("one.inc", "R1 a 0 1\n.include two.inc\n")]);
    let missing = ("E0401", "one.inc".to_owned(), "two.inc".to_owned());
    assert_eq!(folder.problems(".include one.inc"), [missing]);
    // A folder and an endless device are not netlists.
    assert_eq!(folder.problems(".include .")[0].0, "E0401");
    assert_eq!(folder.problems(".include /dev/zero")[0].0, "E0401");
}

#[test]
fn circles_are_reported_where_they_close() {
    let folder = Folder::new(&[
        ("a.inc", ".include b.inc\n"),
        ("b.inc", "R1 a 0 1\n.include ./a.inc\n"),
        ("s.lib", ".lib x\n.lib s.lib y\n.endl\n.lib y\n.lib s.lib x\n.endl\n"),
        ("main.cir", ""),
    ]);
    let circle = ("E0402", "b.inc".to_owned(), "./a.inc".to_owned());
    assert_eq!(folder.problems(".include a.inc"), [circle]);
    assert_eq!(folder.problems(".lib s.lib x")[0].0, "E0402");
    assert_eq!(folder.problems(".include main.cir")[0].0, "E0402");
}

#[test]
fn includes_cannot_explode() {
    // Every file includes the next one ten times: 10^8 lines without a limit.
    let files: Vec<(String, String)> = (0..8)
        .map(|level| (format!("{level}.inc"), format!(".include {}.inc\n", level + 1).repeat(10)))
        .chain([("8.inc".to_owned(), "R1 a 0 1\n".to_owned())])
        .collect();
    let files: Vec<_> = files.iter().map(|(name, text)| (name.as_str(), text.as_str())).collect();
    let problems = Folder::new(&files).problems(".include 0.inc");
    assert!(!problems.is_empty() && problems.iter().all(|(code, ..)| *code == "E0404"));
}

#[test]
fn the_same_file_twice_is_harmless_for_definitions() {
    let folder = Folder::new(&[(
        "defs.inc",
        ".param a=1\n.model dm d\n.func f(x) {x}\n.subckt s a\nR1 a 0 1\n.ends\n",
    )]);
    let text = "title\n.include defs.inc\n.include defs.inc\nX1 a s\nR1 a 0 {a}\n".to_owned();
    let loaded = load(folder.0.join("main.cir"), text, &[]);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    assert!(loaded.deck.is_some());
}

#[test]
fn latin1_comments_do_not_matter() {
    let folder = Folder::new(&[]);
    fs::create_dir_all(&folder.0).unwrap();
    fs::write(folder.0.join("old.lib"), b"* 5 \xb5m process\nR1 a 0 1\n").unwrap();
    assert_eq!(folder.read(".include old.lib").0, ["R1 a 0 1"]);
}

#[test]
fn scripts_of_included_files_run_at_the_place_of_the_include() {
    let script = |word: &str| format!(".control\necho {word}\n.endc\n");
    let folder = Folder::new(&[("a.inc", &script("a")), ("b.inc", &script("b"))]);
    let text = format!(
        "title\n{}.include a.inc\n{}.include b.inc\nR1 a 0 1\n",
        script("first"),
        script("second")
    );
    let loaded = crate::load(folder.path().join("main.cir"), text, &[]);
    let lines: Vec<&str> = loaded.script.iter().map(|(line, _)| line.as_str()).collect();
    // As ngspice 47 does.
    assert_eq!(lines, ["echo first", "echo a", "echo second", "echo b"]);
}

#[test]
fn scripts_run_with_the_section_that_holds_them_and_as_often_as_it_is_read() {
    let script = |word: &str| format!(".control\necho {word}\n.endc\n");
    let library = format!(
        "{}.lib one\n{}R1 a 0 1\n.endl\n.lib two\nR2 a 0 1\n{}.endl\n{}",
        script("outside"),
        script("one"),
        script("two"),
        script("end")
    );
    let folder = Folder::new(&[("a.lib", &library), ("b.inc", &script("b"))]);
    let text = "title\n.include b.inc\n.lib a.lib two\n.include b.inc\nR3 a 0 1\n";
    let loaded = crate::load(folder.path().join("main.cir"), text.to_owned(), &[]);
    let lines: Vec<&str> = loaded.script.iter().map(|(line, _)| line.as_str()).collect();
    // As ngspice 47 does.
    assert_eq!(lines, ["echo b", "echo two", "echo b"]);
}

/// The messages of a netlist that is read with these settings, and its resistors.
fn with_settings(folder: &Folder, body: &str, context: &LoadContext) -> (Vec<Diagnostic>, usize) {
    let text = format!("title\n{body}\n");
    let loaded = load_in(folder.path().join("main.cir"), text, &[], &Changes::default(), context);
    let count = loaded.deck.map_or(0, |deck| deck.main.len());
    (loaded.diagnostics, count)
}

#[test]
fn folders_and_variables_lead_to_the_files_of_a_kit() {
    let folder = Folder::new(&[
        ("kit/corner.lib", ".lib tt\n.include deep.inc\n.endl\n"),
        ("kit/deep.inc", ".param ohms=5\n"),
    ]);
    let body = ".lib corner.lib tt\nR1 a 0 {ohms}\nI1 0 a 1";
    let plain = LoadContext::default();
    let (messages, _) = with_settings(&folder, body, &plain);
    assert!(messages[0].help.as_deref().unwrap().contains("`--spiceinit`"), "{messages:?}");
    let context = LoadContext { folders: vec![folder.path().join("kit")], ..plain.clone() };
    let (messages, count) = with_settings(&folder, body, &context);
    assert!(messages.is_empty() && count == 2, "{messages:?}");
    let context =
        LoadContext { variable: |name| (name == "KIT").then(|| "kit".to_owned()), ..plain };
    for path in ["$KIT/corner.lib", "\"$KIT/corner.lib\"", "${KIT}/corner.lib"] {
        let body = body.replace("corner.lib", path);
        let (messages, count) = with_settings(&folder, &body, &context);
        assert!(messages.is_empty() && count == 2, "{path}: {messages:?}");
    }
    let (messages, _) = with_settings(&folder, &body.replace("corner", "$ROOT/corner"), &context);
    let help = messages[0].help.as_deref().unwrap();
    assert!(help.contains("no environment variable `ROOT`"), "{help}");
}

#[test]
fn models_at_hand_are_read_when_a_netlist_needs_them() {
    let module = "`include \"disciplines.vams\"\nmodule Part(p, n);\ninout p, n;\n\
                  electrical p, n;\nanalog I(p, n) <+ V(p, n);\nendmodule\n";
    let folder = Folder::new(&[("part.va", module), ("broken.va", "module Other(\n")]);
    let models_at_hand = ["broken.va", "part.va"].map(|name| folder.path().join(name)).into();
    let context = LoadContext { models_at_hand, ..LoadContext::default() };
    let body = ".model m part\nN1 a 0 m\nI1 0 a 1";
    let (messages, count) = with_settings(&folder, body, &context);
    assert!(messages.is_empty() && count == 2, "{messages:?}");
    let (messages, _) = with_settings(&folder, &body.replace("m part", "m other"), &context);
    assert!(messages.iter().any(|message| message.code.starts_with("VA")), "{messages:?}");
}

#[test]
fn libraries_give_only_their_subcircuits() {
    let folder = Folder::new(&[]);
    let file = |name: &str, text: &str| crate::SourceFile {
        path: folder.path().join(name),
        text: text.into(),
    };
    let first = ".subckt a x y\nR1 x y 1k\n.ends\nX9 p q a\n.macro c x\nR1 x 0 1\n.eom\n";
    let second = "* title\n.subckt b x y\nX1 x y a\n.ends\n";
    let libraries = [file("first.cdl", first), file("second.spice", second)];
    let parsed = Parsed::read_with_libraries(
        folder.path().join("main.cir"),
        "title\nX1 1 2 b\n",
        &libraries,
        &Changes::default(),
        &LoadContext::default(),
    );
    let found = parsed.diagnostics();
    assert_eq!(found.iter().map(|found| found.code).collect::<Vec<_>>(), ["W0401"], "{found:?}");
    let (mut cells, mut elements) = (Vec::new(), 0);
    for node in &parsed.tree().nodes {
        match node {
            ohmic_syntax::Node::Subcircuit(cell) => cells.push(cell.name.text.clone()),
            _ => elements += 1,
        }
    }
    assert_eq!((cells.join(" "), elements), ("a c b".to_owned(), 1));
}
