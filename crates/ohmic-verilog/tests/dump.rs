//! Value change dumps of modules. Icarus Verilog 12 has written the files in `dumps`, and
//! `tools/compare_iverilog.py --update` does that again.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failure should stop the test")]

use std::collections::BTreeMap;
use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_base::vcd::{Reader, Value};
use ohmic_verilog::{FileText, Library, Limits, Machine, Notice};
use ohmic_veriloga::{NoFiles, Options};

/// What the module `top` writes to its file and as text. Each step is taken twice, the first time
/// to be undone.
fn run(text: &str) -> (Vec<FileText>, String) {
    let library = Library::parse("top.v", text, &NoFiles, &Options::default())
        .unwrap_or_else(|failure| panic!("{failure}"));
    let (design, _) = library
        .build("top", &[], &NoFiles, Limits::default(), &CancelToken::default())
        .unwrap_or_else(|problems| {
            panic!("{}", problems.iter().map(|p| p.render(&library.sources)).collect::<String>())
        });
    let mut machine = Machine::new(Arc::new(design));
    let (mut files, mut out, mut is_over) = (Vec::new(), String::new(), false);
    machine.start(&[]);
    loop {
        for notice in machine.take_notices() {
            match notice {
                Notice::Text(line) | Notice::Warning(line) | Notice::Failure(line) => {
                    out += &(line + "\n")
                }
                Notice::File(file) => files.push(file),
                Notice::Finish => is_over = true,
                Notice::Fault(message, _) => panic!("{message}"),
            }
        }
        let Some(tick) = machine.next().filter(|_| !is_over) else { return (files, out) };
        machine.run(tick, &[]);
        if let Some(further) = machine.next() {
            machine.run(further, &[]);
        }
        machine.rollback();
        machine.run(tick, &[]);
        machine.commit();
    }
}

fn text_of(files: &[FileText]) -> String {
    files.iter().map(|file| file.text.as_str()).collect()
}

/// The values of every signal with the times in picoseconds at which they begin.
fn changes(text: &str) -> BTreeMap<String, Vec<(u64, String)>> {
    let mut reader = Reader::new(text).unwrap();
    let names = reader.names().to_vec();
    let scale = (reader.tick().seconds() * 1e12).round() as u64;
    let mut found: Vec<Vec<(u64, String)>> = vec![Vec::new(); names.len()];
    for change in reader.by_ref() {
        let change = change.unwrap();
        let time = change.time * scale;
        let named = names.iter().zip(&mut found).filter(|(name, _)| name.signal == change.signal);
        for (name, history) in named {
            let value = match change.value {
                Value::Real(value) => value.to_string(),
                bits @ Value::Bits(_) => bits.padded(name.width).unwrap(),
            };
            // The last value of a point of time counts.
            history.pop_if(|(known, _)| *known == time);
            if history.last().is_none_or(|(_, known)| *known != value) {
                history.push((time, value));
            }
        }
    }
    names.into_iter().map(|name| name.path).zip(found).collect()
}

fn same_as_icarus(source: &str, reference: &str) -> usize {
    let (files, _) = run(source);
    assert!(files[0].is_first && files[1..].iter().all(|file| !file.is_first));
    let (own, mut reference) = (changes(&text_of(&files)), changes(reference));
    // Icarus Verilog shows the parameters of generated blocks as well.
    reference.retain(|name, _| !name.ends_with("].i"));
    assert_eq!(own.keys().collect::<Vec<_>>(), reference.keys().collect::<Vec<_>>());
    for (name, history) in &reference {
        assert_eq!(own[name], *history, "{name}");
    }
    reference.values().map(Vec::len).sum()
}

#[test]
fn files_hold_the_same_changes_as_those_of_icarus_verilog() {
    let parts = same_as_icarus(include_str!("dumps/parts.v"), include_str!("dumps/parts.vcd"));
    assert!(parts > 100, "{parts}");
    let lists = same_as_icarus(include_str!("dumps/lists.v"), include_str!("dumps/lists.vcd"));
    assert!(lists > 50, "{lists}");
    let reals = same_as_icarus(include_str!("dumps/reals.v"), include_str!("dumps/reals.vcd"));
    let nets =
        same_as_icarus(include_str!("dumps/real_nets.v"), include_str!("dumps/real_nets.vcd"));
    assert_eq!(nets, 20);
    assert_eq!(reals, 14);
}

#[test]
fn a_file_without_a_name_gets_the_usual_one() {
    let (files, text) = run("module top; reg a; initial begin $dumpvars; a = 1; #1 a = 0;\n\
                             $dumpvars; $dumpfile(\"b\"); $dumpflush; end endmodule");
    assert_eq!(&*files[0].name, "dump.vcd");
    assert!(text.contains("`$dumpvars` has no effect at a later time"), "{text}");
    assert!(text.contains("`$dumpfile` has no effect after"), "{text}");
    assert_eq!(changes(&text_of(&files))["top.a"].len(), 2);
}

#[test]
fn a_limit_ends_the_file() {
    let (files, _) = run("module top; reg [7:0] a; initial begin $dumplimit(500); $dumpvars;\n\
                          for (a = 0; a < 200; a = a + 1) #1; end endmodule");
    let text = text_of(&files);
    assert!(text.len() < 600, "{}", text.len());
    assert!(text.ends_with("$comment The limit of $dumplimit is reached. $end\n"), "{text}");
    assert!(changes(&text)["top.a"].len() > 10);
}

#[test]
fn wrong_arguments_are_errors() {
    for (task, part) in [
        ("$dumpfile", "$dumpfile"),
        ("$dumpfile(a)", "$dumpfile"),
        ("$dumpvars(0, nothing)", "nothing"),
        ("$dumpon(1)", "$dumpon"),
        ("$dumplimit", "$dumplimit"),
        ("$dumpports(a)", "`$dumpports` is not supported"),
    ] {
        let text = format!("module top; reg a; initial {task}; endmodule");
        let library = Library::parse("top.v", &text, &NoFiles, &Options::default()).unwrap();
        let built = library.build("top", &[], &NoFiles, Limits::default(), &CancelToken::default());
        let Err(problems) = built else { panic!("{task} was accepted") };
        let shown: String = problems.iter().map(|p| p.render(&library.sources)).collect();
        assert!(shown.contains(part), "{task}: {shown}");
    }
}
