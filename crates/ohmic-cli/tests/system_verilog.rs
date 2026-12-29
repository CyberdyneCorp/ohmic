//! Test benches in SystemVerilog on the command line: a failed test fails the run.

#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::path::Path;
use std::process::Command;

const BENCH: &str = "`timescale 1ns/1ns
module bench(input logic high, output logic y);
    assign y = high;
    initial begin
        #10 $info(\"begins\");
        TASK
        #10 $display(\"goes on\");
    end
endmodule
";
const DECK: &str = "t\n.hdl bench.sv\nV1 a 0 5\nR1 a 0 1k\nN1 a y bench\nR2 y 0 1k\n\
                    .tran 1n 50n\n.meas tran top max v(y)\n.end\n";

/// The exit code, standard output and standard error for a statement in the bench.
fn ohmic(folder: &str, task: &str, deck: &str, options: &[&str]) -> (i32, String, String) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("bench.sv"), BENCH.replace("TASK", task)).unwrap();
    std::fs::write(folder.join("deck.cir"), deck).unwrap();
    let mut program = Command::new(env!("CARGO_BIN_EXE_ohmic"));
    let output = program.args(["run", "deck.cir"]).args(options).current_dir(folder).output();
    let output = output.unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (output.status.code().unwrap(), text(&output.stdout), text(&output.stderr))
}

#[test]
fn an_error_of_a_module_fails_the_run_and_keeps_the_results() {
    let (code, _, stderr) = ohmic("sv_right", "assert (high);", DECK, &[]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stderr.contains("bench.sv:5:13: `$info` in `bench` at 1e-8 s: begins"), "{stderr}");

    let (code, stdout, stderr) = ohmic("sv_wrong", "assert (!high);", DECK, &[]);
    assert_eq!(code, 1, "{stderr}");
    let message = "bench.sv:6:9: the assertion in `bench` failed at 1e-8 s";
    assert!(stderr.contains(&format!("error: tran: `n1`: {message}")), "{stderr}");
    assert!(stderr.contains("goes on") && stdout.contains("top"), "{stdout}{stderr}");
}

#[test]
fn json_says_that_a_test_has_failed() {
    let (code, stdout, _) = ohmic("sv_json", "$error(\"no\");", DECK, &["--json"]);
    assert_eq!(code, 1);
    assert!(stdout.contains("\"severity\":\"error\"") && stdout.contains("\"status\":\"failed\""));
    let (code, stdout, _) = ohmic("sv_json_warns", "$warning(\"hm\");", DECK, &["--json"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("\"severity\":\"warning\"") && stdout.contains("\"status\":\"ok\""));
}

/// `$fatal` ends the analysis like `$finish`.
#[test]
fn a_script_goes_on_after_a_failed_test_and_fails_at_its_end() {
    let deck = DECK.replace(".end\n", ".control\nrun\necho after\n.endc\n.end\n");
    let (code, stdout, stderr) = ohmic("sv_script", "$fatal(1, \"over\");", &deck, &[]);
    assert_eq!(code, 1, "{stderr}");
    assert!(stdout.contains("after") && !stderr.contains("goes on"), "{stdout}{stderr}");
    assert!(stderr.contains("`$fatal` in `bench` at 1e-8 s: over"), "{stderr}");
}
