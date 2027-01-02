//! An output never destroys a file that the program reads.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Every file that the netlist reads, in whatever way.
const NETLIST: &str = "title
.include part.inc
.lib corners.lib tt
.hdl load.va
.model m load
V1 a 0 1
R1 a 0 {r}
N1 a 0 m
A1 [d1] steps
.model steps d_source(input_file=steps.txt)
.hdl rom.v
.model words rom
N2 b1 b0 words
.tran 1u 2u
.meas tran i find v(a) at=1u
";

const FILES: [(&str, &str); 9] = [
    ("part.inc", ".param r=1k\n"),
    ("corners.lib", ".lib tt\nR2 a 0 1k\n.endl\n"),
    (
        "load.va",
        "`include \"disciplines.vams\"\n`include \"value.vh\"\nmodule load(p, n);\n\
         inout p, n;\nelectrical p, n;\nanalog I(p, n) <+ V(p, n) / `R;\nendmodule\n",
    ),
    ("value.vh", "`define R 1000\n"),
    ("steps.txt", "0 0s\n1u 1s\n"),
    (
        "rom.v",
        "module rom(output [1:0] b);\nreg [1:0] words [0:0];\n\
         initial $readmemh(\"rom.hex\", words);\nassign b = words[0];\nendmodule\n",
    ),
    ("rom.hex", "3\n"),
    (".spiceinit", "set num_threads=1\n"),
    ("a.spec", ".netlist a.cir\n.limit i min=0\n.variable r min=1k max=2k\n"),
];

/// A new folder with these files and `a.cir`.
fn folder(name: &str, netlist: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("outputs-{name}"));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    for (name, text) in FILES {
        std::fs::write(folder.join(name), text).unwrap();
    }
    std::fs::write(folder.join("a.cir"), netlist).unwrap();
    folder
}

fn contents(folder: &Path) -> BTreeMap<String, String> {
    let files = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    let read = |path: PathBuf| {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        (name, std::fs::read_to_string(path).unwrap())
    };
    files.map(read).collect()
}

/// The exit code and the messages.
fn ohmic(folder: &Path, args: &[&str]) -> (i32, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ohmic"));
    let ran = command.current_dir(folder).args(args).stdin(Stdio::null()).output().unwrap();
    (ran.status.code().unwrap(), String::from_utf8_lossy(&ran.stderr).into_owned())
}

#[track_caller]
fn refused(folder: &Path, args: &[&str]) {
    let before = contents(folder);
    let (code, messages) = ohmic(folder, args);
    assert!(messages.contains("would destroy a file that was read"), "{args:?}: {messages}");
    assert_eq!(code, 2, "{args:?}: {messages}");
    assert!(contents(folder) == before, "{args:?} changed a file");
}

#[test]
fn no_file_of_a_netlist_is_overwritten() {
    let folder = folder("run", NETLIST);
    let (code, messages) = ohmic(&folder, &["run", "a.cir", "-o", "new.csv"]);
    assert_eq!(code, 0, "{messages}");
    let read = FILES.iter().map(|(name, _)| *name).filter(|name| *name != "a.spec");
    for name in read.chain(["a.cir"]) {
        refused(&folder, &["run", "a.cir", "-f", "csv", "-o", name]);
        refused(&folder, &["sweep", "a.cir", "--param", "r=1k,2k", "-f", "raw", "-o", name]);
    }
}

/// Formats follow from the extension in these commands, so links stand for the files.
#[cfg(unix)]
#[test]
fn other_names_of_a_file_are_recognised() {
    let folder = folder("links", NETLIST);
    for (name, file) in [("csv", "a.cir"), ("json", "rom.hex"), ("inc", "part.inc")] {
        std::fs::hard_link(folder.join(file), folder.join(format!("hard.{name}"))).unwrap();
        std::os::unix::fs::symlink(file, folder.join(format!("soft.{name}"))).unwrap();
    }
    std::fs::write(folder.join("old.json"), "earlier results").unwrap();
    for kind in ["hard", "soft"] {
        let [csv, json, inc] = ["csv", "json", "inc"].map(|name| format!("{kind}.{name}"));
        refused(&folder, &["run", "a.cir", "-o", &csv]);
        // The first file is good, and is not emptied either.
        refused(&folder, &["verify", "a.spec", "-o", "old.json", "-o", &csv]);
        refused(&folder, &["verify", "a.spec", "-o", "old.json", "--points", &csv]);
        refused(&folder, &["verify", "a.spec", "-o", "old.json", "--waveforms", &json]);
        refused(&folder, &["rank", "a.spec", "-o", "old.json", "-o", &csv]);
        refused(&folder, &["faults", "a.spec", "-o", &json]);
        refused(&folder, &["optimize", "a.spec", "-o", "old.json", "-o", &inc]);
    }
}

/// A kit is often started with no settings at all, and results can go nowhere.
#[cfg(unix)]
#[test]
fn a_device_is_read_and_written() {
    let folder = folder("device", NETLIST);
    let args = ["run", "a.cir", "--spiceinit", "/dev/null", "-f", "csv", "-o", "/dev/null"];
    let (code, messages) = ohmic(&folder, &args);
    assert_eq!(code, 0, "{messages}");
}

#[test]
fn a_script_keeps_what_was_read_but_may_write_its_own_files_again() {
    let netlist = |script: &str| format!("{NETLIST}.control\n{script}\n.endc\n.end\n");
    for name in ["rom.hex", "value.vh", "part.inc", "steps.txt"] {
        let folder = folder("script", &netlist(&format!("op\necho x > {name}\necho x >> {name}")));
        let before = contents(&folder);
        let (code, messages) = ohmic(&folder, &["run", "a.cir"]);
        assert_eq!(code, 1, "{messages}");
        assert_eq!(messages.matches("would destroy").count(), 2, "{name}: {messages}");
        assert!(contents(&folder) == before, "{name}");
    }
    // Nothing of a script runs if the results have no place.
    let folder = folder("script", &netlist("op\necho x > new.txt"));
    refused(&folder, &["run", "a.cir", "-f", "csv", "-o", "rom.hex"]);
    std::fs::write(folder.join("more.txt"), "*ng_script\necho more\n").unwrap();
    let script = "op\nsource more.txt\necho x > more.txt";
    std::fs::write(folder.join("a.cir"), netlist(script)).unwrap();
    let (code, messages) = ohmic(&folder, &["run", "a.cir"]);
    assert!(code == 1 && messages.contains("would destroy"), "{messages}");
    // Results of an earlier run are read, too, but those of this script are its own.
    let script = "op\nwrite a.raw\nload a.raw\nwrite a.raw";
    std::fs::write(folder.join("a.cir"), netlist(script)).unwrap();
    let (code, messages) = ohmic(&folder, &["run", "a.cir"]);
    assert_eq!(code, 0, "{messages}");
    std::fs::write(folder.join("a.cir"), netlist("op\nload a.raw\necho x > a.raw")).unwrap();
    let (code, messages) = ohmic(&folder, &["run", "a.cir"]);
    assert!(code == 1 && messages.contains("would destroy"), "{messages}");
    let script = "foreach r 1 2\necho title > own.cir\necho R1 a 0 $r >> own.cir\n\
                  echo V1 a 0 1 >> own.cir\nsource own.cir\nop\nend";
    std::fs::write(folder.join("a.cir"), netlist(script)).unwrap();
    let (code, messages) = ohmic(&folder, &["run", "a.cir"]);
    assert_eq!(code, 0, "{messages}");
}

#[test]
fn a_drawing_is_not_replaced_by_its_netlist() {
    let folder = folder("drawing", NETLIST);
    let drawing = "(kicad_sch (version 20231120) (generator \"eeschema\") (uuid \"a\") \
                   (paper \"A4\") (lib_symbols))\n";
    std::fs::write(folder.join("a.kicad_sch"), drawing).unwrap();
    refused(&folder, &["netlist", "a.kicad_sch", "--nets", "-o", "a.kicad_sch"]);
}
