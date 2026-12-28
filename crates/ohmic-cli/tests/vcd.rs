//! Value change dumps on the command line.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::Path;
use std::process::Command;

use ohmic_base::vcd::{Reader, Value};
use ohmic_results::read_raw;

/// Runs a netlist beside its module. Returns the exit code, the messages and the file.
fn ohmic(name: &str, module: &str, deck: &str, options: &[&str]) -> (i32, String, String) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("own.v"), module).unwrap();
    std::fs::write(folder.join("deck.cir"), deck).unwrap();
    let mut program = Command::new(env!("CARGO_BIN_EXE_ohmic"));
    program.args(["run", "deck.cir"]).args(options).current_dir(&folder);
    if !options.contains(&"-o") {
        program.args(["-o", "out.vcd"]);
    }
    let output = program.output().unwrap();
    let text = std::fs::read_to_string(folder.join("out.vcd")).unwrap_or_default();
    let messages = String::from_utf8_lossy(&output.stderr).into_owned();
    (output.status.code().unwrap(), messages, text)
}

/// The values of a signal with their times in seconds.
fn values(text: &str, path: &str) -> Vec<(f64, String)> {
    let mut reader = Reader::new(text).unwrap();
    let find = |name: &&ohmic_base::vcd::Named| name.path == path;
    let named = reader.names().iter().find(find).unwrap_or_else(|| panic!("{text}")).clone();
    let tick = reader.tick().seconds();
    let changes = reader.by_ref().map(Result::unwrap);
    let own = changes.filter(|change| change.signal == named.signal);
    own.map(|change| (change.time as f64 * tick, change.value.padded(named.width).unwrap()))
        .collect()
}

#[test]
fn the_converter_of_the_examples_shows_its_codes() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let read = |name: &str| std::fs::read_to_string(examples.join(name)).unwrap();
    let deck = read("sar_converter.cir").replace("sar_converter.v", "own.v");
    let (code, messages, text) = ohmic("vcd_converter", &read("sar_converter.v"), &deck, &[]);
    assert_eq!(code, 0, "{messages}");
    let number = |value: &str| u32::from_str_radix(value, 2).unwrap();
    let codes: Vec<u32> =
        values(&text, "x1.n1.result").iter().map(|(_, value)| number(value)).collect();
    // The module prints every code, also one that is the same as the last, and begins with 0.
    let mut said: Vec<u32> = vec![0];
    said.extend(
        messages.lines().filter_map(|line| line.rsplit_once("code ")?.1.parse::<u32>().ok()),
    );
    said.dedup();
    assert_eq!(codes, said);
    // All bits of a trial change at one time, though they go to analog nodes.
    let trial = values(&text, "x1.n1.trial");
    assert_eq!(trial[1].1, "10000000");
    assert_eq!(trial[2].1, "11000000");
}

const HOLD: &str = "`timescale 1ns/1ps\nmodule hold(input [1:0] d, input en, output [1:0] q);\n\
                    assign #1 q = en ? d : 2'bzz;\nendmodule\n";
const HOLD_DECK: &str = "Three states\n.hdl own.v\n\
    Ve en 0 pulse(0 5 10n 1p 1p 20n)\nV1 d1 0 5\nV0 d0 0 pulse(0 5 15n 1p 1p 100n)\n\
    N1 [d1 d0] en [q1 q0] hold\n.tran 1n 50n\n.end\n";

#[test]
fn open_nodes_are_z() {
    let (code, messages, text) = ohmic("vcd_open", HOLD, HOLD_DECK, &[]);
    assert_eq!(code, 0, "{messages}");
    let found = values(&text, "n1.q");
    let states: Vec<&str> = found.iter().map(|(_, value)| value.as_str()).collect();
    assert_eq!(states, ["xx", "zz", "10", "11", "zz"], "{text}");
    let expected = [0.0, 1e-9, 11e-9, 16e-9, 31e-9];
    for ((at, _), expected) in found.iter().zip(expected) {
        assert!((at - expected).abs() < 0.1e-9, "{at} is not {expected}");
    }
}

#[test]
fn users_group_bits_and_add_analog_signals() {
    let deck =
        "Two sources\nVa a 0 pulse(0 2 1n 2n 2n 3n)\nVb b 0 2\nRa a b 1k\n.tran 0.1n 10n\n.end\n";
    let (code, messages, _) = ohmic("vcd_analog", "", deck, &[]);
    assert_eq!(code, 2);
    assert!(messages.contains("there are no digital signals"), "{messages}");
    let (code, messages, text) =
        ohmic("vcd_analog", "", deck, &["--bus", "both=b,a@1.5", "--analog"]);
    assert_eq!(code, 0, "{messages}");
    let found = values(&text, "circuit.both");
    let states: Vec<&str> = found.iter().map(|(_, value)| value.as_str()).collect();
    assert_eq!(states, ["10", "11", "10"]);
    assert!((found[1].0 - 2.5e-9).abs() < 1e-13 && (found[2].0 - 6.5e-9).abs() < 1e-13);
    assert!(text.contains(" i(va) $end"), "{text}");
}

#[test]
fn a_saved_difference_is_not_left_out_in_silence() {
    let deck = "Difference\nVa a 0 2\nRa a b 1k\nRb b 0 1k\n\
                .save v(a,b) v(b)\n.tran 1n 10n\n.end\n";
    let (code, messages, text) = ohmic("vcd_difference", "", deck, &["--analog"]);
    assert_eq!(code, 0, "{messages}");
    assert!(messages.contains("`v(a,b)` is not in the VCD file"), "{messages}");
    assert!(text.contains(" b $end") && !text.contains(" a $end"), "{text}");
}

#[test]
fn a_second_analysis_begins_the_file_of_a_module_anew() {
    let module = "`timescale 1ns/1ps\nmodule count(input c, output reg [3:0] q);\n\
                  initial begin q = 0; $dumpfile(\"own.vcd\"); $dumpvars; end\n\
                  always @(posedge c) q <= q + 1;\nendmodule\n";
    let late = module.replace("$dumpvars;", "$dumpvars; #30 $dumpvars;");
    let deck = "Twice\n.hdl own.v\nVc c 0 pulse(0 5 5n 1n 1n 9n 20n)\n\
                N1 c [q3 q2 q1 q0] count\n.tran 1n 20u\n.tran 1n 200n\n.end\n";
    let (code, messages, _) = ohmic("vcd_twice", module, deck, &["-o", "x.csv"]);
    assert_eq!(code, 0, "{messages}");
    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("vcd_twice/own.vcd");
    let text = std::fs::read_to_string(file).unwrap();
    let found = values(&text, "count.q");
    assert_eq!(found.len(), 11, "{text}");
    assert!(found.last().unwrap().0 < 200e-9);
    // The file already has its names. This is a warning, not a text of the module.
    let (code, messages, _) = ohmic("vcd_late", &late, deck, &["-o", "x.csv", "--strict"]);
    assert_ne!(code, 0, "{messages}");
    assert!(messages.contains("warning: ") && messages.contains("at a later time"), "{messages}");
}

#[test]
fn what_does_not_fit_is_refused_before_the_run() {
    let deck = "Test\nVa a 0 1\nRa a 0 1k\n.op\n.param w=1\n.end\n";
    let sweep = deck.replace(".op", ".tran 1n 10n\n.step param w 1 2 1");
    for (deck, options, part) in [
        (deck, &["--analog"][..], "no results of `.tran`"),
        (&sweep, &["--analog"], "only one `.tran` analysis at one point"),
        (&deck.replace(".op", ".tran 1n 10n"), &["--bus", "a[1:0]"], "no nodes `a1` to `a0`"),
        (deck, &["--analog", "--format", "csv"], "are for a VCD file"),
    ] {
        let (code, messages, text) = ohmic("vcd_refused", "", deck, options);
        assert_eq!((code, text.as_str()), (2, ""), "{messages}");
        assert!(messages.contains(part), "{messages}");
    }
}

#[test]
fn a_dump_plays_again_in_another_circuit() {
    let (code, messages, first) = ohmic("vcd_first", HOLD, HOLD_DECK, &[]);
    assert_eq!(code, 0, "{messages}");
    let deck = "Again\nA1 [b1 b0] src\nR1 x 0 1k\n\
                .model src d_source(input_file=\"own.v\" signals=\"n1.q\")\n.tran 1n 50n\n.end\n";
    let (code, messages, again) = ohmic("vcd_again", &first, deck, &["--bus", "b[1:0]"]);
    assert_eq!(code, 0, "{messages}");
    assert_eq!(values(&again, "circuit.b"), values(&first, "n1.q"));
    let wrong = deck.replace("n1.q", "n1.p");
    let (code, messages, _) = ohmic("vcd_again", &first, &wrong, &["--bus", "b[1:0]"]);
    assert_eq!(code, 2);
    assert!(messages.contains("the file has no signal `n1.p`"), "{messages}");
}

const NUMBERS: &str = "`timescale 1ns/1ps\nmodule steps(output wreal y, output wreal [1:0] pair);\n\
    real s;\nassign y = s, pair[1] = -s, pair[0] = 2 * s;\n\
    initial begin s = 0.25; #10 s = 1.75; $display(\"%.2f %g %e\", s, y, s); #10 s = -0.5; end\n\
    endmodule\n";
const NUMBERS_DECK: &str = "Numbers\n.hdl own.v\nN1 y [p1 p0] steps\nR1 p1 0 1k\n.tran 1n 30n\n\
    .meas tran middle find v(y) at=15n\n.meas tran most max v(p0)\n.save v(y) v(p0) v(p1)\n.end\n";

#[test]
fn real_numbers_on_nets_are_in_every_output() {
    let run = |format: &[&str]| {
        let (code, messages, vcd) = ohmic("vcd_numbers", NUMBERS, NUMBERS_DECK, format);
        assert_eq!(code, 0, "{messages}");
        (messages, vcd)
    };
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("vcd_numbers");
    let (messages, text) = run(&[]);
    assert!(messages.contains("1.75 0.25 1.750000e+00"), "{messages}");
    assert!(text.contains("$var real 64 ") && !text.contains(" p1 $end"), "{text}");
    let steps = |name: &str| -> Vec<(u32, f64)> {
        let mut reader = Reader::new(&text).unwrap();
        let named = reader.names().iter().find(|named| named.path == name).unwrap().clone();
        let tick = reader.tick().seconds();
        let changes = reader.by_ref().map(Result::unwrap);
        let own = changes.filter(|change| change.signal == named.signal);
        own.map(|change| match change.value {
            Value::Real(value) => ((change.time as f64 * tick / 1e-9).round() as u32, value),
            other => panic!("{other:?}"),
        })
        .collect()
    };
    assert_eq!(steps("circuit.y"), [(0, 0.25), (10, 1.75), (20, -0.5)]);
    assert_eq!(steps("circuit.p0"), [(0, 0.5), (10, 3.5), (20, -1.0)]);

    run(&["-o", "x.csv"]);
    let csv = std::fs::read_to_string(folder.join("x.csv")).unwrap();
    let mut lines = csv.lines().map(|line| line.split(',').collect::<Vec<_>>());
    let head = lines.next().unwrap();
    let column = head.iter().position(|name| name.contains("v(y)")).unwrap();
    let mut found: Vec<f64> = lines.map(|line| line[column].parse().unwrap()).collect();
    found.dedup();
    assert_eq!(found, [0.25, 1.75, -0.5], "{csv}");

    run(&["-o", "x.raw"]);
    let raw = std::fs::File::open(folder.join("x.raw")).unwrap();
    let table = read_raw(std::io::BufReader::new(raw)).unwrap().remove(0).table;
    let names: Vec<&str> = table.info.variables.iter().map(|found| found.name.as_str()).collect();
    let mut found = table.columns[names.iter().position(|name| *name == "v(y)").unwrap()].clone();
    found.dedup();
    assert_eq!(found, [0.25, 1.75, -0.5]);
}

#[test]
fn numbers_on_nets_are_measured_and_printed() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("vcd_numbers_shown");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("own.v"), NUMBERS).unwrap();
    let deck = NUMBERS_DECK.replace(".end\n", ".print tran v(y) v(p0)\n.end\n");
    std::fs::write(folder.join("deck.cir"), deck).unwrap();
    let mut program = Command::new(env!("CARGO_BIN_EXE_ohmic"));
    let output = program.args(["run", "deck.cir"]).current_dir(&folder).output().unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(output.status.success(), "{text}");
    let value = |name: &str| {
        let line = text.lines().find(|line| line.trim_start().starts_with(name));
        line.unwrap_or_else(|| panic!("{text}")).to_owned()
    };
    assert!(value("middle").contains("1.75") && value("most").contains("3.5"), "{text}");
    assert!(text.contains("v(y)") && text.contains("v(p0)"), "{text}");
}
