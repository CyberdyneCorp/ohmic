//! Models in Verilog-A on the command line: their texts, exit codes and mistakes.

#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::path::Path;
use std::process::Command;

const MODEL: &str = "`include \"disciplines.vams\"
module va_resistor(p, n);
    inout p, n;
    electrical p, n;
    parameter real r = 1 from (0:inf);
    parameter integer talk = 0;
    analog begin
        if (talk == 1) $strobe(\"%m has %g V\", V(p, n));
        if (talk == 2) $warning(\"it is warm\");
        if (talk == 3 && V(p, n) > 0.5) $fatal(1, \"too hot\");
        if (talk == 4) $fatal(1, \"no such part\");
        I(p, n) <+ V(p, n) / r;
    end
endmodule
";
const DECK: &str =
    "t\n.hdl m.va\n.model m va_resistor r=1k talk=0\nN1 a 0 m\nI1 0 a 1m\n.op\n.end\n";

/// Runs a subcommand on a netlist beside `m.va`. Returns the exit code, standard output
/// and standard error.
fn ohmic(command: &str, folder: &str, [model, deck]: [&str; 2]) -> (i32, String, String) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("m.va"), model).unwrap();
    std::fs::write(folder.join("deck.cir"), deck).unwrap();
    let mut program = Command::new(env!("CARGO_BIN_EXE_ohmic"));
    let output = program.args([command, "deck.cir"]).current_dir(folder).output().unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (output.status.code().unwrap(), text(&output.stdout), text(&output.stderr))
}

#[test]
fn texts_and_warnings_of_a_model_are_shown() {
    let (code, stdout, stderr) = ohmic("run", "va_quiet", [MODEL, DECK]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("v(a)  1 V"), "{stdout}");
    assert_eq!(stderr, "");

    let (code, _, stderr) = ohmic("run", "va_text", [MODEL, &DECK.replace("talk=0", "talk=1")]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stderr.trim_end(), "note: n1 has 1 V");

    let (code, _, stderr) = ohmic("run", "va_warns", [MODEL, &DECK.replace("talk=0", "talk=2")]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stderr.contains("warning") && stderr.contains("it is warm"), "{stderr}");
}

#[test]
fn a_fatal_error_of_a_model_ends_the_run() {
    let (code, _, stderr) = ohmic("run", "va_fatal", [MODEL, &DECK.replace("talk=0", "talk=3")]);
    assert_eq!(code, 1, "{stderr}");
    assert!(stderr.contains("n1") && stderr.contains("too hot"), "{stderr}");

    // One that follows from the parameters is a mistake in the netlist.
    let (code, _, stderr) = ohmic("run", "va_refuses", [MODEL, &DECK.replace("talk=0", "talk=4")]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("n1: no such part") && stderr.contains("deck.cir:4:1"), "{stderr}");
}

#[test]
fn mistakes_are_shown_where_they_are() {
    let deck = DECK.replace("m.va", "missing.va");
    let (code, _, stderr) = ohmic("check", "va_missing", [MODEL, &deck]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("deck.cir:2:6"), "{stderr}");
    assert_eq!(stderr.matches("error[").count(), 1, "{stderr}");

    let model = MODEL.replace("V(p, n) / r", "V(p, n) / resistance");
    let (code, _, stderr) = ohmic("check", "va_mistake", [&model, DECK]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("m.va:12:30"), "{stderr}");
    assert_eq!(stderr.matches("error[").count(), 1, "{stderr}");
}

#[test]
fn the_guide_shows_what_its_example_gives() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/guide/verilog-a.md");
    let guide = std::fs::read_to_string(path).unwrap();
    let mut blocks = guide.split("\n```").skip(1).step_by(2).map(|block| {
        let (_, text) = block.split_once('\n').unwrap();
        text.to_owned()
    });
    let [model, deck, output] = [(); 3].map(|()| blocks.next().unwrap());
    let deck = deck.replace("square_diode.va", "m.va");
    let (code, stdout, stderr) = ohmic("run", "va_guide", [&model, &deck]);
    assert_eq!((code, stdout.trim_end(), stderr.as_str()), (0, output.trim_end(), ""));
}

/// The source of the compiled model takes its place, so nothing of the script is missing.
#[test]
fn a_script_that_only_loads_a_model_passes_strictly_in_every_command() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("only-osdi");
    std::fs::create_dir_all(&folder).unwrap();
    let model = "`include \"disciplines.vams\"\nmodule part(p, n);\ninout p, n;\n\
                 electrical p, n;\nanalog I(p, n) <+ V(p, n) / 50;\nendmodule\n";
    std::fs::write(folder.join("part.va"), model).unwrap();
    let specification = ".netlist a.cir\n.limit i max=0\n.minimize i\n.variable v1 min=1 max=2\n";
    std::fs::write(folder.join("a.spec"), specification).unwrap();
    for (script, strict) in [("", 0), ("\nop", 2)] {
        let deck = format!(
            "t\n.param x=1\nV1 a 0 1\n.model m part\nN1 a 0 m\n.op\n.meas op i find i(v1)\n\
             .control\npre_osdi part.osdi{script}\n.endc\n.end\n"
        );
        std::fs::write(folder.join("a.cir"), deck).unwrap();
        for args in [
            &["sweep", "a.cir", "--param", "x=1,2"][..],
            &["verify", "a.spec"],
            &["rank", "a.spec"],
            &["faults", "a.spec"],
            &["optimize", "a.spec"],
        ] {
            let mut command = Command::new(env!("CARGO_BIN_EXE_ohmic"));
            let ran = command.current_dir(&folder).args(args).arg("--strict").output().unwrap();
            let messages = String::from_utf8_lossy(&ran.stderr);
            assert_eq!(messages.contains("W0101"), strict == 2, "{args:?}: {messages}");
            if strict == 2 || args[0] != "faults" {
                assert_eq!(ran.status.code(), Some(strict), "{args:?}: {messages}");
            }
        }
    }
}
