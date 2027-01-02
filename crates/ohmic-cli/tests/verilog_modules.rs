//! Digital Verilog on the command line: the example of the guide, exit codes and mistakes.

#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::path::Path;
use std::process::Command;

use ohmic_base::vcd::{Reader, Value};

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
    let file = deck.split_once(".hdl ").and_then(|(_, rest)| rest.split_whitespace().next());
    let file = file.unwrap().trim_matches('"');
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
fn the_example_in_systemverilog_prints_what_the_guide_says() {
    let [module, deck, expected] = page("systemverilog.md");
    let (code, stdout, stderr) = ohmic("systemverilog_guide", &module, &deck);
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
    let mut reader = Reader::new(&text).unwrap();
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

#[test]
fn a_module_writes_outside_the_folder_of_the_netlist_only_with_permission() {
    let [module, deck] = dumping("../verilog_outside.vcd");
    let outside = Path::new(env!("CARGO_TARGET_TMPDIR")).join("verilog_outside.vcd");
    let _ = std::fs::remove_file(&outside);
    let deck = deck.replace(".end", ".param p=1\n.end");
    let (_, _, stderr) = ohmic("verilog_access", &module, &deck);
    assert!(stderr.contains("--allow-write"), "{stderr}");
    assert!(!outside.exists());
    for command in [&["run"][..], &["sweep", "--param", "p=1,2"]] {
        for (permission, is_written) in [(None, false), (Some("--allow-write"), true)] {
            let _ = std::fs::remove_file(&outside);
            let mut program = Command::new(env!("CARGO_BIN_EXE_ohmic"));
            program.current_dir(outside.with_file_name("verilog_access"));
            let output = program.args(command).arg("deck.cir").args(permission).output().unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(outside.exists(), is_written, "{command:?}: {stderr}");
            assert_eq!(stderr.contains("--allow-write"), !is_written, "{command:?}: {stderr}");
        }
    }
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

/// The other files of the same module are complete.
#[test]
fn a_file_that_cannot_be_written_stops_no_other() {
    let [module, deck, _] = guide();
    let tasks = "integer f, g; initial begin f = $fopen(\"own.txt\"); g = $fopen(\"deck.cir\", \"w\"); \
                 $fdisplay(g, \"lost\"); $fdisplay(f, \"kept\"); #30 $fdisplay(f, \"%0d\", $time); end\nendmodule";
    let module = module.replacen("endmodule", tasks, 1);
    let (code, _, stderr) = ohmic("verilog_two_files", &module, &deck);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stderr.matches("is not written").count(), 1, "{stderr}");
    let text = std::fs::read_to_string(written("verilog_two_files", "own.txt")).unwrap();
    assert_eq!(text, "kept\n30\n");
}

/// The file of `$dumpvars` also has what only the analog half uses, with the times of its changes.
#[test]
fn a_dump_holds_the_variables_of_both_halves() {
    let module = "`include \"disciplines.vams\"\n`timescale 1ns/1ps\n\
        module charger(a, d); inout a; electrical a; output d; reg d; real held, twice; integer count;\n\
        analog begin @(timer(10n, 20n)) begin held = V(a); count = count + 1; end I(a) <+ 0; end\n\
        initial begin $dumpfile(\"both.vcd\"); $dumpvars; d = 0; twice = 0; end\n\
        always #25 begin d = ~d; twice = 2 * held; end\nendmodule\n";
    let deck =
        "both\n.hdl charger.vams\nV1 a 0 pwl(0 0 100n 1)\nN1 a d charger\n.tran 1n 59n\n.end\n";
    let (code, _, stderr) = ohmic("mixed_dump", module, deck);
    assert_eq!(code, 0, "{stderr}");
    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("mixed_dump/both.vcd");
    let text = std::fs::read_to_string(file).unwrap();
    let mut reader = Reader::new(&text).unwrap();
    let names = reader.names().to_vec();
    let mut found: Vec<(String, u64, f64)> = Vec::new();
    for change in reader.by_ref() {
        let change = change.unwrap();
        let name = names.iter().find(|name| name.signal == change.signal).unwrap();
        let value = match change.value {
            Value::Real(value) => value,
            Value::Bits(bits) => u32::from_str_radix(bits, 2).unwrap().into(),
        };
        found.push((name.path.clone(), change.time, value));
    }
    for (name, expected) in [
        ("charger.held", [(0, 0.0), (10_000, 0.1), (30_000, 0.3), (50_000, 0.5)].as_slice()),
        ("charger.count", &[(0, 0.0), (10_000, 1.0), (30_000, 2.0), (50_000, 3.0)]),
        ("charger.twice", &[(0, 0.0), (25_000, 0.2), (50_000, 1.0)]),
        ("charger.d", &[(0, 0.0), (25_000, 1.0), (50_000, 0.0)]),
    ] {
        let own: Vec<_> = found.iter().filter(|(path, ..)| path == name).collect();
        assert_eq!(own.len(), expected.len(), "{name}: {own:?}");
        for ((_, time, value), (at, wanted)) in own.into_iter().zip(expected) {
            assert!(time == at && (value - wanted).abs() < 1e-9, "{name}: {time} {value}");
        }
    }
}

/// The test bench of the converter writes its codes beside the netlist without a permission, and
/// its result decides about the exit code.
#[test]
fn the_bench_of_the_converter_writes_its_codes() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sar_adc");
    std::fs::create_dir_all(&folder).unwrap();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    for name in ["sar_adc_10b.vams", "tb_sar_adc_10b.vams"] {
        std::fs::copy(examples.join(name), folder.join(name)).unwrap();
    }
    let deck = std::fs::read_to_string(examples.join("sar_adc_10b.cir")).unwrap();
    let run = |place: &str, parameters: &str| {
        let line = "\nN1 tb_sar_adc_10b";
        assert_eq!(deck.matches(&format!("{line}\n")).count(), 1);
        let deck = deck.replace(line, &format!("{line} N_RAMP=4 N_SINE=32 CYCLES=1 {parameters}"));
        std::fs::write(folder.join("sar_adc_10b.cir"), deck).unwrap();
        let mut program = Command::new(env!("CARGO_BIN_EXE_ohmic"));
        let path = folder.join("sar_adc_10b.cir");
        let output = program.arg("run").arg(path).current_dir(folder.join(place)).output().unwrap();
        (output.status.code().unwrap(), String::from_utf8_lossy(&output.stderr).into_owned())
    };
    let (code, stderr) = run("", "");
    assert!(code == 0 && stderr.contains("PASS: 36 conversions"), "{stderr}");
    let codes = std::fs::read_to_string(folder.join("sar_adc_results.csv")).unwrap();
    let lines: Vec<&str> = codes.lines().collect();
    assert_eq!(lines[0], "phase,sample,vin_v,ideal,dout,error_lsb");
    assert!(lines.len() == 37 && lines[36].starts_with("SINE,31,"), "{codes}");

    let (code, stderr) = run("", "v_off=1");
    assert!(code == 2 && stderr.contains("v_off"), "{stderr}");
    let (code, stderr) = run("", "SIGMA=0.1");
    assert!(code == 1 && stderr.contains("conversions are more than 0.51 LSB off"), "{stderr}");
    let (code, stderr) = run("..", "");
    assert!(code == 0 && stderr.contains("needs `ohmic run --allow-write`"), "{stderr}");
}

/// The bench of the PLL ends with exit code 1 if the loop does not lock, and writes each period into a file.
/// The loop is faster than that of the example, and its VCO slower.
#[test]
fn the_bench_of_the_pll_decides_about_the_exit_code() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pll");
    std::fs::create_dir_all(&folder).unwrap();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    for name in ["pll_cp_intn.vams", "tb_pll_cp_intn.vams"] {
        std::fs::copy(examples.join(name), folder.join(name)).unwrap();
    }
    let deck = std::fs::read_to_string(examples.join("pll_cp_intn.cir")).unwrap();
    let run = |parameters: &str| {
        let line = "\nN1 tb_pll_cp_intn";
        assert_eq!(deck.matches(&format!("{line}\n")).count(), 1);
        let fast = "DIV_N=4 F_FREE=32meg K_VCO=8meg C1_LP=200p C2_LP=20p T_SETTLE=18u";
        let deck = deck.replace(line, &format!("{line} {fast} {parameters}"));
        std::fs::write(folder.join("pll_cp_intn.cir"), deck).unwrap();
        let mut program = Command::new(env!("CARGO_BIN_EXE_ohmic"));
        let output =
            program.args(["run", "pll_cp_intn.cir"]).current_dir(&folder).output().unwrap();
        (output.status.code().unwrap(), String::from_utf8_lossy(&output.stderr).into_owned())
    };
    let (code, stderr) = run("");
    assert!(code == 0 && stderr.contains("PASS"), "{stderr}");
    let trace = std::fs::read_to_string(folder.join("pll_trace.csv")).unwrap();
    let lines: Vec<&str> = trace.lines().collect();
    assert_eq!(lines[0], "time_s,vctrl_v,f_out_mhz,phase_error_ns,locked");
    assert!(lines.len() > 300 && lines.last().unwrap().ends_with(",1"), "{}", lines.len());

    let (code, stderr) = run("R_LP=100 TRACE=0");
    assert!(code == 1 && stderr.contains("of 8 checks failed"), "{stderr}");
}

/// The bench of the buck converter ends with exit code 1 if one of its checks fails, and writes the output into a
/// file. The clock is a quarter of that of the example.
#[test]
fn the_bench_of_the_buck_converter_decides_about_the_exit_code() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("buck");
    std::fs::create_dir_all(&folder).unwrap();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    for name in ["buck_sync_digital.vams", "tb_buck_sync_digital.vams"] {
        std::fs::copy(examples.join(name), folder.join(name)).unwrap();
    }
    let deck = std::fs::read_to_string(examples.join("buck_sync_digital.cir")).unwrap();
    let run = |parameters: &str| {
        let line = "\nN1 tb_buck_sync_digital";
        assert_eq!(deck.matches(&format!("{line}\n")).count(), 1);
        let coarse =
            "PWM_PERIOD=25 T_CLK=400 DEAD_STEPS=1 KP=0.0125 KI=0.003 KD=0.175 SOFT_START=50";
        let deck = deck.replace(line, &format!("{line} {coarse} {parameters}"));
        std::fs::write(folder.join("buck_sync_digital.cir"), deck).unwrap();
        let mut program = Command::new(env!("CARGO_BIN_EXE_ohmic"));
        let output =
            program.args(["run", "buck_sync_digital.cir"]).current_dir(&folder).output().unwrap();
        (output.status.code().unwrap(), String::from_utf8_lossy(&output.stderr).into_owned())
    };
    let (code, stderr) = run("T_START=1m T_STEP=0.7m T_STEADY=0.2m");
    assert!(code == 0 && stderr.contains("PASS"), "{stderr}");
    let trace = std::fs::read_to_string(folder.join("buck_trace.csv")).unwrap();
    let lines: Vec<&str> = trace.lines().collect();
    assert_eq!(lines[0], "time_s,vout_v,i_load_a,pwm_hs,pwm_ls");
    assert!(lines.len() > 700, "{}", lines.len());

    let (code, stderr) = run("T_START=20u T_STEP=10u T_STEADY=20u TRACE=0");
    assert!(code == 1 && stderr.contains("of 12 checks failed"), "{stderr}");
}
