//! Modules that write their history. Icarus Verilog 12 has written the same to the files beside
//! them; `tools/compare_iverilog.py --update` does that again, and `--random` makes more modules.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failure should stop the test")]

use std::path::Path;
use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_verilog::{Library, Limits, Machine, Notice};
use ohmic_veriloga::{NoFiles, Options};

/// Everything that the module `top` writes. Each step is taken twice, the first time to be undone,
/// so that an undo which forgets something shows as well.
fn history(name: &str, text: &str) -> String {
    let library = Library::parse(name, text, &NoFiles, &Options::default())
        .unwrap_or_else(|failure| panic!("{failure}"));
    let (design, _) = library
        .build("top", &[], &NoFiles, Limits::default(), &CancelToken::default())
        .unwrap_or_else(|problems| {
            panic!("{}", problems.iter().map(|p| p.render(&library.sources)).collect::<String>())
        });
    let mut machine = Machine::new(Arc::new(design));
    let mut out = String::new();
    machine.start(&[]);
    loop {
        for notice in machine.take_notices() {
            match notice {
                Notice::Text(line) | Notice::Warning(line) => out.push_str(&(line + "\n")),
                Notice::File(_) | Notice::Finish => {}
                Notice::Fault(message, _) => panic!("{name}: {message}"),
            }
        }
        let Some(tick) = machine.next() else { return out };
        machine.run(tick, &[]);
        if let Some(further) = machine.next() {
            machine.run(further, &[]);
        }
        machine.rollback();
        machine.run(tick, &[]);
        machine.commit();
    }
}

#[test]
fn modules_write_the_same_as_in_icarus_verilog() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/modules");
    let mut count = 0;
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|extension| extension != "v") {
            continue;
        }
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        let own = history(&name, &std::fs::read_to_string(&path).unwrap());
        let reference = std::fs::read_to_string(path.with_extension("out")).unwrap();
        // The program is not consistent in when a digit without any known bit is a capital letter.
        let (own, reference) = (own.to_lowercase(), reference.to_lowercase());
        for (number, (own, reference)) in own.lines().zip(reference.lines()).enumerate() {
            assert_eq!(own, reference, "{name}, line {}", number + 1);
        }
        assert_eq!(own.lines().count(), reference.lines().count(), "{name}");
        count += 1;
    }
    assert!(count >= 41, "only {count} modules were found");
}
