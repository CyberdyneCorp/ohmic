//! ngspice loads the same test models and gets the same results.
//!
//! This also shows that the declarations of this crate, which the test models
//! share, have the layout that ngspice expects.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod common;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{column, deck, distance, library, resample, run};
use ohmic_results::{Table, read_raw};

/// The tolerances are tight because either program stops iterating at them.
const CIRCUIT: &str = "\
.model rmod va_resistor r=1k tc1=1e-3
.model dmod va_diode is=1e-14 rs=5 cj0=2p tt=1n kf=1e-15
.model bare va_diode is=1e-12 n=1.5 cj0=20p vj=0.7
.model cmod va_capacitor
.model lmod va_inductor
V1 in 0 dc 1 ac 1 sin(1 3 1meg)
N1 in b rmod
N2 b a lmod l=100u
N3 a 0 dmod
N4 a 0 cmod c=10p
N5 a k bare
N6 k 0 rmod r=100
.temp 40
.options reltol=1e-6 abstol=1e-15 vntol=1e-9 chgtol=1e-17
";
const ANALYSES: [&str; 5] =
    ["op", "dc V1 -5 5 0.5", "ac dec 5 1k 1g", "tran 2n 2u 0 2n", "noise v(a) V1 dec 5 1 1meg"];

/// The program named by `NGSPICE`, or the one on the path.
fn ngspice() -> Option<PathBuf> {
    let program = std::env::var_os("NGSPICE").map_or_else(|| "ngspice".into(), PathBuf::from);
    Command::new(&program).arg("-v").output().ok().map(|_| program)
}

fn run_ngspice(program: &Path, minor: u32) -> Vec<Table> {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let raw = folder.join(format!("ngspice_0{minor}.raw"));
    let _ = std::fs::remove_file(&raw);
    let mut control = format!(".control\npre_osdi {}\nset appendwrite\n", library(minor).display());
    for analysis in ANALYSES {
        control.push_str(analysis);
        if analysis.starts_with("noise") {
            control.push_str("\nsetplot noise1");
        }
        control.push_str(&format!("\nwrite {}\n", raw.display()));
    }
    let input = folder.join(format!("ngspice_0{minor}.cir"));
    std::fs::write(&input, format!("test\n{CIRCUIT}{control}.endc\n.end\n")).unwrap();
    let output = Command::new(program).arg("-b").arg(&input).output().unwrap();
    let bytes = std::fs::read(&raw)
        .unwrap_or_else(|_| panic!("ngspice: {}", String::from_utf8_lossy(&output.stderr)));
    read_raw(bytes.as_slice()).unwrap().into_iter().map(|plot| plot.table).collect()
}

#[test]
fn ngspice_agrees() {
    let Some(program) = ngspice() else {
        // Written directly, because the test harness hides `eprintln!`.
        writeln!(std::io::stderr(), "skipped: ngspice was not found; set NGSPICE to its path")
            .unwrap();
        return;
    };
    let dotted: String = ANALYSES.iter().map(|analysis| format!(".{analysis}\n")).collect();
    for minor in [3, 4] {
        let expected = run_ngspice(&program, minor);
        let actual = run(&deck(minor, &format!("{CIRCUIT}{dotted}")));
        for (expected, name) in expected.iter().zip(["op", "dc", "ac", "tran", "noise"]) {
            let actual = actual.iter().find(|table| table.info.analysis == name).unwrap();
            let columns: &[&str] = match name {
                "noise" => &["onoise_spectrum", "inoise_spectrum"],
                _ => &["v(a)", "v(b)", "v(k)", "i(v1)"],
            };
            for column_name in columns {
                let mut values = column(actual, column_name).to_vec();
                let reference = column(expected, column_name);
                if name == "tran" {
                    let time = column(actual, "time");
                    values = resample((time, &values), column(expected, "time"));
                }
                let error = distance(&values, reference);
                // Both choose their own time steps, so waveforms differ more.
                let limit = if name == "tran" { 3e-3 } else { 1e-6 };
                assert!(error < limit, "0.{minor} {name} {column_name}: {error:e}");
            }
        }
    }
}
