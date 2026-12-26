//! `--device`: the answers of a GPU, its name in reports, and what is refused.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::io::Write;
use std::process::{Command, Output, Stdio};

/// An amplifier whose operating point needs several iterations everywhere.
const AMPLIFIER: &str = "common emitter with an active load
.param r=1k
vcc vcc 0 5
vin in 0 0.65
rb in b {r}
q1 c b e n
re e 0 100
m1 c g vcc vcc p w=20u l=1u
m2 g g vcc vcc p w=20u l=1u
r2 g 0 {20*r}
d1 c x dd
r3 x 0 {5*r}
.model n npn(is=1e-15 bf=100 vaf=50)
.model p pmos(vto=-0.8 kp=40u lambda=0.02)
.model dd d(is=1e-14 rs=5)
.op
.end
";

fn ohmic(args: &[&str], deck: &str, environment: &[(&str, &str)]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ohmic"))
        .args(args)
        .envs(environment.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(deck.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Runs a sweep on the CPU or the GPU and returns its CSV and its messages.
fn sweep(device: &str) -> Output {
    let args = ["sweep", "-", "-p", "r=500:5000:10", "--device", device, "-f", "csv"];
    ohmic(&args, AMPLIFIER, &[])
}

/// Whether the machine has no GPU. The skip is written past the test runner,
/// which hides what a passing test prints.
#[cfg(feature = "gpu")]
fn skipped(run: &Output) -> bool {
    let missing = text(&run.stderr).contains("no GPU found");
    if missing {
        assert_eq!(run.status.code(), Some(2));
        let mut stderr = std::io::stderr();
        writeln!(stderr, "skipped: --device gpu: no GPU found").unwrap();
    }
    missing
}

#[cfg(feature = "gpu")]
fn numbers(csv: &[u8]) -> Vec<Vec<f64>> {
    let rows = text(csv);
    let rows = rows.lines().skip(1).filter(|line| !line.is_empty());
    rows.map(|row| row.split(',').map(|cell| cell.parse().unwrap()).collect()).collect()
}

#[test]
#[cfg(feature = "gpu")]
fn a_gpu_gives_the_answers_of_the_cpu_and_is_named() {
    let gpu = sweep("gpu");
    if skipped(&gpu) {
        return;
    }
    let messages = text(&gpu.stderr);
    assert!(gpu.status.success(), "{messages}");
    // Not one of the 451 points may have needed the CPU.
    let named = messages.lines().any(|line| line.contains("solved by") && line.ends_with(": 451"));
    assert!(named && !messages.contains("solved by CPU"), "{messages}");
    let cpu = sweep("cpu");
    assert!(text(&cpu.stderr).contains("solved by CPU: 451"));
    let (gpu, cpu) = (numbers(&gpu.stdout), numbers(&cpu.stdout));
    assert_eq!((gpu.len(), cpu.len()), (451, 451));
    for (got, want) in gpu.iter().flatten().zip(cpu.iter().flatten()) {
        assert!((got - want).abs() <= 1e-6 * want.abs() + 1e-9, "{got} instead of {want}");
    }
}

#[test]
#[cfg(feature = "gpu")]
fn json_names_the_device_of_every_analysis() {
    let cpu = ohmic(&["run", "-", "--json"], AMPLIFIER, &[]);
    assert!(text(&cpu.stdout).contains(r#""name":"op","device":"CPU""#));
    let gpu = ohmic(&["run", "-", "--json", "--device", "gpu"], AMPLIFIER, &[]);
    if !skipped(&gpu) {
        let json = text(&gpu.stdout);
        assert!(json.contains("(vulkan)") || json.contains("(metal)"), "{json}");
        assert!(!json.contains(r#""device":"CPU""#), "{json}");
    }
}

/// Points at a Vulkan driver that does not exist, so that there is no GPU.
#[test]
#[cfg(all(feature = "gpu", target_os = "linux"))]
fn a_missing_gpu_is_an_error_that_leaves_the_results_alone() {
    let hidden =
        [("VK_DRIVER_FILES", "/nonexistent.json"), ("VK_ICD_FILENAMES", "/nonexistent.json")];
    let output = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("kept.csv");
    std::fs::write(&output, "earlier results").unwrap();
    let args = ["run", "-", "-o", output.to_str().unwrap(), "--device", "gpu"];
    let run = ohmic(&args, AMPLIFIER, &hidden);
    assert_eq!(run.status.code(), Some(2));
    assert!(text(&run.stderr).contains("no GPU found"), "{}", text(&run.stderr));
    assert_eq!(std::fs::read_to_string(&output).unwrap(), "earlier results");
    // `auto` does not need one.
    assert!(ohmic(&["run", "-", "--device", "auto"], AMPLIFIER, &hidden).status.success());
}

/// These are refused before anybody looks for a GPU.
#[test]
fn what_a_gpu_cannot_do_is_refused() {
    let refusal = |deck: &str| {
        let run = ohmic(&["run", "-", "--device", "gpu"], deck, &[]);
        assert_eq!(run.status.code(), Some(2));
        text(&run.stderr)
    };
    let transient = refusal(&AMPLIFIER.replace(".op", ".op\n.tran 1u 1m"));
    assert!(transient.contains("select `op` alone"), "{transient}");
    let script = refusal(&AMPLIFIER.replace(".end", ".control\nop\n.endc\n.end"));
    assert!(script.contains("--no-script"), "{script}");
}

#[test]
#[cfg(not(feature = "gpu"))]
fn a_build_without_gpu_support_says_so() {
    let run = sweep("gpu");
    assert_eq!(run.status.code(), Some(2));
    assert!(text(&run.stderr).contains("without the feature `gpu`"));
}

#[test]
fn a_script_names_the_device_that_ran_it() {
    const NOTE: &str = "the script ran its analyses on the CPU";
    let messages = |script: &str, options: &[&str]| {
        let deck = AMPLIFIER.replace(".op\n.end", &format!(".control\n{script}\n.endc\n.end"));
        let run = ohmic(&[&["run", "-"], options].concat(), &deck, &[]);
        assert!(run.status.success(), "{}", text(&run.stderr));
        text(&run.stderr)
    };
    for device in ["cpu", "auto"] {
        let shown = messages("op", &["--device", device]);
        assert!(shown.contains(NOTE), "{device}: {shown}");
    }
    assert!(!messages("op", &[]).contains(NOTE), "nobody asked");
    // Analyses that follow the script are counted as without one.
    let shown = messages("op", &["--device", "cpu", "-a", "op"]);
    assert!(shown.contains(NOTE) && shown.contains("solved by CPU: 1"), "{shown}");
    let shown = messages("echo nothing", &["--device", "cpu", "-a", "op"]);
    assert!(!shown.contains(NOTE) && shown.contains("solved by CPU: 1"), "{shown}");
}
