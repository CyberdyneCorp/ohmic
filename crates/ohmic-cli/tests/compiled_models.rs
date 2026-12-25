//! `.osdi` with and without the feature that loads compiled models.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::Path;
use std::process::Command;

/// Runs a subcommand on a netlist, and returns the exit code, standard output
/// and standard error.
fn ohmic(command: &str, name: &str, deck: &str) -> (i32, String, String) {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, deck).unwrap();
    let output =
        Command::new(env!("CARGO_BIN_EXE_ohmic")).arg(command).arg(&path).output().unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (output.status.code().unwrap(), text(&output.stdout), text(&output.stderr))
}

#[test]
fn a_file_that_cannot_be_loaded_is_the_only_error() {
    let deck = "t\n.osdi missing.osdi\n.model m res r=1\nN1 a 0 m\nI1 0 a 1\n.op\n.end\n";
    let (code, _, stderr) = ohmic("check", "missing_model.cir", deck);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("missing_model.cir:2:7"), "{stderr}");
    assert_eq!(stderr.matches("error[").count(), 1, "{stderr}");
    if cfg!(feature = "osdi") {
        assert!(stderr.contains("cannot load"), "{stderr}");
    } else {
        assert!(stderr.contains("this build cannot load compiled Verilog-A models"), "{stderr}");
        assert!(stderr.contains("--features osdi"), "{stderr}");
    }
}

/// The library that the tests of `ohmic-osdi` build.
#[cfg(feature = "osdi")]
fn test_models() -> Option<std::path::PathBuf> {
    use std::env::consts::{DLL_PREFIX, DLL_SUFFIX};
    let name = format!("examples/{DLL_PREFIX}osdi_models_04{DLL_SUFFIX}");
    let program = Path::new(env!("CARGO_BIN_EXE_ohmic"));
    Some(program.parent()?.join(name)).filter(|path| path.exists())
}

#[cfg(feature = "osdi")]
#[test]
fn a_compiled_model_simulates_and_its_texts_are_shown() {
    let Some(library) = test_models() else {
        // Written directly, because the test harness hides `eprintln!`.
        let message = "skipped: run `cargo build -p ohmic-osdi --examples` first";
        std::io::Write::write_all(&mut std::io::stderr(), format!("{message}\n").as_bytes())
            .unwrap();
        return;
    };
    let deck = format!(
        "t\n.osdi '{}'\n.model m va_resistor r=1k talk=1\nN1 a 0 m\nI1 0 a 1m\n.op\n.end\n",
        library.display()
    );
    let (code, stdout, stderr) = ohmic("run", "compiled_model.cir", &deck);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("v(a)  1 V"), "{stdout}");
    assert!(stderr.contains("note: n1: hello"), "{stderr}");
    // `$fatal` ends the run, and a message says which element is to blame.
    let (code, _, stderr) = ohmic("run", "fatal.cir", &deck.replace("talk=1", "talk=2"));
    assert_eq!(code, 1, "{stderr}");
    assert!(stderr.contains("warning: n1: fatal: too hot"), "{stderr}");
}
