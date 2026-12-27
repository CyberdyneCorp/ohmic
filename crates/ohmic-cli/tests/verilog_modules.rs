//! Digital Verilog on the command line: the example of the guide, exit codes and mistakes.

#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::path::Path;
use std::process::Command;

/// The first blocks of a page in Verilog, for the netlist, and for what it prints.
fn page(name: &str) -> [String; 3] {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/guide").join(name);
    let text = std::fs::read_to_string(path).unwrap();
    ["verilog", "spice", "text"].map(|language| {
        let (_, block) = text.split_once(&format!("```{language}\n")).unwrap();
        block.split_once("```").unwrap().0.to_owned()
    })
}

fn guide() -> [String; 3] {
    page("verilog.md")
}

/// Runs a netlist beside the module that it names. Returns the exit code and what it prints.
fn ohmic(folder: &str, module: &str, deck: &str) -> (i32, String, String) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(folder);
    std::fs::create_dir_all(&folder).unwrap();
    let file = if deck.contains("charger.vams") { "charger.vams" } else { "counter.v" };
    std::fs::write(folder.join(file), module).unwrap();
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
fn the_example_with_both_halves_prints_what_the_guide_says() {
    let [module, deck, expected] = page("verilog-ams.md");
    let (code, stdout, stderr) = ohmic("mixed_guide", &module, &deck);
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
