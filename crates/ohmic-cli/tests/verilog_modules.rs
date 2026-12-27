//! Digital Verilog on the command line: the example of the guide, exit codes and mistakes.

#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::path::Path;
use std::process::Command;

/// The first blocks of the guide in Verilog, for the netlist, and for what it prints.
fn guide() -> [String; 3] {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/guide/verilog.md");
    let text = std::fs::read_to_string(path).unwrap();
    ["verilog", "spice", "text"].map(|language| {
        let (_, block) = text.split_once(&format!("```{language}\n")).unwrap();
        block.split_once("```").unwrap().0.to_owned()
    })
}

/// Runs a netlist beside `counter.v`. Returns the exit code and what it prints.
fn ohmic(folder: &str, module: &str, deck: &str) -> (i32, String, String) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("counter.v"), module).unwrap();
    std::fs::write(folder.join("deck.cir"), deck).unwrap();
    let mut program = Command::new(env!("CARGO_BIN_EXE_ohmic"));
    let output = program.args(["run", "deck.cir"]).current_dir(folder).output().unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (output.status.code().unwrap(), text(&output.stdout), text(&output.stderr))
}

#[test]
fn the_example_of_the_guide_prints_what_it_says() {
    let [module, deck, expected] = guide();
    let (code, stdout, stderr) = ohmic("verilog_guide", &module, &deck);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(format!("{stderr}{stdout}").trim_end(), expected.trim_end());
}

#[test]
fn a_mistake_is_shown_with_its_line() {
    let [module, deck, _] = guide();
    let (code, _, stderr) = ohmic("verilog_mistake", &module.replace("q + 1", "p + 1"), &deck);
    assert_ne!(code, 0);
    assert!(
        stderr.contains("there is no `p` here") && stderr.contains("counter.v:11:"),
        "{stderr}"
    );
    assert!(stderr.contains("q <= #2 p + 1;"), "{stderr}");
}

#[test]
fn a_module_without_an_end_ends_the_run() {
    let [module, deck, _] = guide();
    let endless = module.replace("$display(\"%0d ns: full\", $time)", "while (1) ;");
    let (code, _, stderr) = ohmic("verilog_endless", &endless, &deck);
    assert_eq!(code, 1, "{stderr}");
    assert!(stderr.contains("n1: counter.v:14:17: the module does not come to rest"), "{stderr}");
}

/// The counter of the guide with the tasks that write its signals to a file.
fn dumping(file: &str) -> [String; 2] {
    let [module, deck, _] = guide();
    let tasks = format!("initial begin $dumpfile(\"{file}\"); $dumpvars; end\nendmodule");
    [module.replacen("endmodule", &tasks, 1), deck]
}

fn written(folder: &str, file: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join(folder).join(file)
}

#[test]
fn a_module_writes_a_value_change_dump() {
    let [module, deck] = dumping("counter.vcd");
    let (code, _, stderr) = ohmic("verilog_dump", &module, &deck);
    assert_eq!(code, 0);
    assert!(!stderr.contains("warning"), "{stderr}");
    let text = std::fs::read_to_string(written("verilog_dump", "counter.vcd")).unwrap();
    let mut reader = ohmic_base::vcd::Reader::new(&text).unwrap();
    let q = reader.names().iter().find(|name| name.path == "counter.q").unwrap().clone();
    assert_eq!(q.range, Some((1, 0)));
    let is_count = |change: &ohmic_base::vcd::Change<'_>| change.signal == q.signal;
    let values: Vec<String> = reader
        .by_ref()
        .map(Result::unwrap)
        .filter(is_count)
        .map(|change| change.value.padded(2).unwrap())
        .collect();
    // It is full twice in the time of the example.
    let expected = ["00", "01", "10", "11", "00", "01", "10", "11"];
    assert!(values.windows(8).any(|part| part == expected), "{values:?}");

    // In a script the last analysis leaves its file, beside the place that `cd` chose.
    let script = deck.replace(".end", ".control\nrun\n.endc\n.end");
    std::fs::remove_file(written("verilog_dump", "counter.vcd")).unwrap();
    let (code, _, stderr) = ohmic("verilog_dump", &module, &script);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(std::fs::read_to_string(written("verilog_dump", "counter.vcd")).unwrap(), text);
}

/// `--no-script` promises that a netlist writes nothing.
#[test]
fn without_scripts_a_netlist_writes_no_file() {
    let [module, deck] = dumping("counter.vcd");
    let script =
        deck.replace(".end", ".control\nrun\nwrite all.raw\necho x > note.txt\n.endc\n.end");
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("verilog_no_files");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("counter.v"), &module).unwrap();
    std::fs::write(folder.join("deck.cir"), script).unwrap();
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_ohmic"));
    let output = command.current_dir(&folder).args(["run", "--no-script", "deck.cir"]).output();
    let output = output.unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{stderr}");
    assert!(stderr.contains("the file `counter.vcd` is not written: no files are"), "{stderr}");
    let files = std::fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().file_name());
    let mut files: Vec<_> = files.collect();
    files.sort();
    assert_eq!(files, ["counter.v", "deck.cir"]);
}

#[test]
fn a_module_cannot_overwrite_the_netlist() {
    for (folder, file) in [("verilog_dump_deck", "deck.cir"), ("verilog_dump_own", "./counter.v")] {
        let [module, deck] = dumping(file);
        let (code, _, stderr) = ohmic(folder, &module, &deck);
        assert_eq!(code, 0, "{stderr}");
        assert!(stderr.contains(&format!("the file `{file}` is not written: ")), "{stderr}");
        assert_eq!(std::fs::read_to_string(written(folder, "deck.cir")).unwrap(), deck);
        assert_eq!(std::fs::read_to_string(written(folder, "counter.v")).unwrap(), module);
    }
}
