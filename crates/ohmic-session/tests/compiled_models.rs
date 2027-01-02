//! Netlists for ngspice that load compiled models: their Verilog-A sources come in their place.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::collections::BTreeMap;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::{CancelToken, Severity};
use ohmic_session::context::folders_among;
use ohmic_session::{BatchSettings, LoadContext, Loaded, NetlistFiles, Session};

/// Files in memory, without links and `..`.
#[derive(Debug)]
struct Memory(BTreeMap<PathBuf, String>);

impl NetlistFiles for Memory {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        let is_known = self.0.contains_key(path);
        is_known.then(|| path.to_owned()).ok_or_else(|| Error::from(ErrorKind::NotFound))
    }

    fn folders_in(&self, path: &Path) -> Vec<PathBuf> {
        folders_among(self.0.keys(), path)
    }

    fn read(&self, identity: &Path) -> Result<Vec<u8>> {
        Ok(self.0[identity].clone().into_bytes())
    }
}

/// A resistor in Verilog-A.
fn part(name: &str, resistance: f64) -> String {
    format!(
        "`include \"disciplines.vams\"\nmodule {name}(p, n);\n    inout p, n;\n    \
         electrical p, n;\n    analog I(p, n) <+ V(p, n) / {resistance};\nendmodule\n"
    )
}

/// Reads `/work/deck.cir` with these files.
fn load(files: &[(&str, String)], netlist: &str) -> (Option<Session>, Loaded) {
    let files = files.iter().map(|(name, text)| (PathBuf::from(name), text.clone()));
    let context = LoadContext {
        files: Arc::new(Memory(files.collect())),
        variable: |name| (name == "KIT").then(|| "/kit".to_owned()),
        ..LoadContext::default()
    };
    let text = format!("test\nV1 a 0 1\n{netlist}\n.op\n.end\n");
    Session::parse_in("/work/deck.cir".into(), text, &[], context)
}

/// The resistance of the part between `a` and ground, without any message.
#[track_caller]
fn resistance(files: &[(&str, String)], netlist: &str) -> f64 {
    let (session, loaded) = load(files, netlist);
    let other = loaded.diagnostics.iter().filter(|found| found.code != "W0101");
    assert_eq!(other.count(), 0, "{netlist}\n{:?}", loaded.diagnostics);
    let cancel = CancelToken::default();
    let point = session.unwrap().run_all(&BatchSettings::new(&cancel)).unwrap().remove(0);
    let table = &point.analyses[0].tables[0];
    let column = table.info.variables.iter().position(|column| column.name == "i(v1)").unwrap();
    -1.0 / table.columns[column][0]
}

fn script(command: &str) -> String {
    format!(".model m part\nN1 a 0 m\n.control\n{command}\nrun\n.endc")
}

/// The code, the message and the advice of each message that is not about the script.
fn problems(loaded: &Loaded) -> Vec<(Severity, &str, String)> {
    let found = loaded.diagnostics.iter().filter(|found| found.code != "W0101");
    found
        .map(|found| {
            let help = found.help.clone().unwrap_or_default();
            (found.severity, found.code, format!("{}; {help}", found.message))
        })
        .collect()
}

#[test]
fn every_command_with_a_compiled_model_finds_its_source() {
    let kit = [("/kit/verilog-a/part/part.va", part("part", 50.0))];
    for command in [
        "pre_osdi /kit/spice/osdi/part.osdi",
        "osdi /kit/spice/osdi/part.osdi",
        "PRE_OSDI '$KIT/spice/osdi/part.osdi' $ with a comment",
        "pre_osdi {$KIT}/spice/part.osdi ; the same",
        "pre_osdi ${KIT}/part.osdi",
        "if 0\npre_osdi $KIT/part.osdi\nend",
        "pre_osdi\n+ $KIT/part.osdi",
    ] {
        assert!((resistance(&kit, &script(command)) - 50.0).abs() < 1e-9, "{command}");
    }
    for statement in [
        ".osdi \"$KIT/osdi/part.osdi\"",
        ".pre_osdi '$KIT/osdi/part.osdi'",
        ".osdi $KIT/osdi/part.osdi $ with a comment",
        ".OSDI /kit/r.osdi ${KIT}/osdi/part.osdi",
    ] {
        let files = [kit.clone(), [("/kit/r.va", part("r", 1.0))]].concat();
        let netlist = format!("{statement}\n.model m part\nN1 a 0 m");
        assert!((resistance(&files, &netlist) - 50.0).abs() < 1e-9, "{statement}");
    }
}

#[test]
fn sources_are_beside_the_file_or_in_a_folder_of_the_kit() {
    for place in [
        "/work/osdi/part.va",
        "/work/osdi/verilog-a/part.va",
        "/work/verilog-a/part.va",
        "/work/verilog-a/other/part.va",
        "/verilog-a/part/part.va",
    ] {
        let files = [(place, part("part", 20.0))];
        let (session, loaded) = load(&files, &script("pre_osdi osdi/part.osdi"));
        assert!(session.is_some(), "{place}: {:?}", loaded.diagnostics);
        let [note] = &loaded.notes[..] else { panic!("{:?}", loaded.notes) };
        assert!(note.contains(place) && note.contains("`part`"), "{note}");
    }
    for place in ["/work/part.va", "/work/verilog-a/deep/er/part.va", "/work/osdi/Part.va"] {
        let files = [(place, part("part", 20.0))];
        assert!(load(&files, &script("pre_osdi osdi/part.osdi")).0.is_none(), "{place}");
    }
}

/// A relative name starts at the file that has it, or at the main netlist.
#[test]
fn included_files_can_name_compiled_models() {
    let inner = ".model m part\n.control\npre_osdi osdi/part.osdi\n.endc\n".to_owned();
    for place in ["/work/lib/osdi/part.va", "/work/osdi/part.va"] {
        let files = [("/work/lib/a.inc", inner.clone()), (place, part("part", 30.0))];
        let found = resistance(&files, ".include lib/a.inc\nN1 a 0 m");
        assert!((found - 30.0).abs() < 1e-9, "{place}");
    }
}

/// The compiled file itself is never read, but it tells which of several folders is meant.
#[test]
fn the_folder_with_the_compiled_file_counts() {
    let files = [
        ("/work/lib/a.inc", ".control\npre_osdi osdi/part.osdi\n.endc\n".to_owned()),
        ("/work/lib/osdi/part.va", part("part", 30.0)),
        ("/work/osdi/part.va", part("part", 40.0)),
        ("/work/osdi/part.osdi", String::new()),
    ];
    let found = resistance(&files, ".include lib/a.inc\n.model m part\nN1 a 0 m");
    assert!((found - 40.0).abs() < 1e-9, "{found}");
}

#[test]
fn a_model_without_a_source_gets_a_warning_with_the_places() {
    // The netlist runs if it does not need the model.
    let unused = "R1 a 0 1\n.control\npre_osdi lib/part.osdi $NONE/b.osdi\n.endc";
    let (session, loaded) = load(&[], unused);
    assert!(session.is_some());
    let found = problems(&loaded);
    let [(Severity::Warning, "W0404", first), (Severity::Warning, "W0404", second)] = &found[..]
    else {
        panic!("{found:?}")
    };
    for expected in ["`lib/part.osdi`", "`part.va`", "`/work/lib`", "`verilog-a`", ".hdl"] {
        assert!(first.contains(expected), "{first}");
    }
    assert!(second.contains("no environment variable `NONE`"), "{second}");
    assert!(loaded.notes.is_empty());
    for nothing in [".osdi", ".control\npre_osdi $ nothing\n.endc", ".control\nosdi\n.endc"] {
        let (_, loaded) = load(&[], &format!("R1 a 0 1\n{nothing}"));
        let found = problems(&loaded);
        assert!(found.len() == 1 && found[0].2.contains("names no compiled model"), "{found:?}");
    }
    // Otherwise the error about the element follows.
    let (session, loaded) = load(&[], &script("pre_osdi lib/part.osdi"));
    assert!(session.is_none());
    let codes: Vec<_> = problems(&loaded).iter().map(|(_, code, _)| *code).collect();
    assert_eq!(codes, ["E0607", "W0404"]);
}

#[test]
fn two_sources_that_fit_are_named_and_not_read() {
    let files = [
        ("/kit/osdi/part.va", part("part", 10.0)),
        ("/kit/verilog-a/old/part.va", part("part", 20.0)),
        ("/kit/verilog-a/new/part.va", part("part", 30.0)),
    ];
    let (session, loaded) = load(&files, &script("pre_osdi /kit/osdi/part.osdi"));
    assert!(session.is_none());
    let found = problems(&loaded);
    let (_, _, message) = found.iter().find(|(_, code, _)| *code == "W0404").unwrap();
    assert!(files.iter().all(|(name, _)| message.contains(name)), "{message}");
    // The advice helps, and ends the warning.
    let netlist =
        format!(".hdl /kit/verilog-a/new/part.va\n{}", script("pre_osdi /kit/osdi/part.osdi"));
    assert!((resistance(&files, &netlist) - 30.0).abs() < 1e-9);
}

#[test]
fn only_sources_that_the_netlist_needs_are_compiled() {
    let broken = part("other", 1.0).replace("endmodule", "");
    let files = [("/kit/part.va", part("part", 50.0)), ("/kit/other.va", broken)];
    let commands = "pre_osdi /kit/other.osdi /kit/part.osdi";
    assert!((resistance(&files, &script(commands)) - 50.0).abs() < 1e-9);
    // The mistake is shown in the source.
    let (session, loaded) =
        load(&files, ".model m other\nN1 a 0 m\n.control\npre_osdi /kit/other.osdi\n.endc");
    assert!(session.is_none());
    let error = loaded.diagnostics.iter().find(|found| found.severity == Severity::Error).unwrap();
    let source = &loaded.sources[error.span.source.0 as usize];
    assert_eq!(source.path, Path::new("/kit/other.va"), "{error:?}");
    // A built-in type needs no file.
    let files = [("/kit/r.va", part("r", 50.0))];
    let netlist = ".model m r\nR1 a 0 m r=5\n.control\npre_osdi /kit/r.osdi\n.endc";
    assert!((resistance(&files, netlist) - 5.0).abs() < 1e-9);
    assert!(load(&files, netlist).1.notes.is_empty());
}

/// Only the compiler knows what a file with hidden names has, so the others come first.
#[test]
fn a_broken_source_does_not_stop_a_netlist_that_another_serves() {
    let broken = "`include \"nothing.inc\"\n".to_owned();
    let comment = "/* module part was here */\nmodule other(p);\n".to_owned();
    for text in [broken, comment] {
        let files = [("/kit/other.va", text), ("/kit/part.va", part("part", 50.0))];
        let found = resistance(&files, &script("pre_osdi /kit/other.osdi /kit/part.osdi"));
        assert!((found - 50.0).abs() < 1e-9, "{found}");
    }
}

/// `gain` is a code model, so a module of that name cannot be used.
#[test]
fn a_source_that_a_built_in_model_hides_is_named() {
    let files = [("/kit/gain.va", part("gain", 50.0))];
    let netlist = ".model m gain\nN1 a 0 m\n.control\npre_osdi /kit/gain.osdi\n.endc";
    let (session, loaded) = load(&files, netlist);
    assert!(session.is_none());
    let found = problems(&loaded);
    let hidden = found.iter().find(|(_, code, _)| *code == "W0402");
    assert!(hidden.is_some_and(|(.., text)| text.contains("/kit/gain.va")), "{found:?}");
}

/// Some models have their modules in another file, or under the name of a macro.
#[test]
fn hidden_module_names_do_not_hide_the_source() {
    let macros = part("`NAME", 60.0).replace("module", "`define NAME part\nmodule");
    let macros = macros.replace("end`define NAME part\nmodule", "endmodule");
    for own in ["`include \"body.inc\"\n".to_owned(), macros] {
        let files = [("/kit/part.va", own), ("/kit/body.inc", part("part", 60.0))];
        let found = resistance(&files, &script("pre_osdi /kit/part.osdi"));
        assert!((found - 60.0).abs() < 1e-9, "{found}");
    }
}
