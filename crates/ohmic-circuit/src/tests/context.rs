//! What the surroundings of a netlist can forbid.

use std::collections::HashMap;
use std::io::{Error, ErrorKind, Result};
use std::path::Path;
use std::sync::{Arc, Mutex};

use super::*;
use crate::{LoadLimits, NetlistFiles};

/// Files that change between two loads.
#[derive(Debug)]
struct Changing(Mutex<HashMap<PathBuf, String>>);

impl NetlistFiles for Changing {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        let known = self.0.lock().unwrap().contains_key(path);
        known.then(|| path.to_owned()).ok_or_else(|| Error::from(ErrorKind::NotFound))
    }

    fn read(&self, identity: &Path) -> Result<Vec<u8>> {
        Ok(self.0.lock().unwrap()[identity].clone().into_bytes())
    }
}

#[test]
fn a_verilog_a_file_is_compiled_again_when_a_file_that_it_includes_changes() {
    let model = "`include \"disciplines.vams\"\n`include \"body.inc\"\n";
    let body = "module part(p, n);\ninout p, n;\nelectrical p, n;\n\
                analog I(p, n) <+ V(p, n);\nendmodule\n";
    let files = [("va/part.va", model), ("va/body.inc", body)];
    let files = files.map(|(path, text)| (PathBuf::from(path), text.to_owned()));
    let files = Arc::new(Changing(Mutex::new(files.into())));
    let context = LoadContext { files: files.clone(), ..LoadContext::default() };
    let netlist = ".hdl va/part.va\n.model m part\nN1 a 0 m\nI1 0 a 1";
    for _ in 0..2 {
        assert_eq!(codes(netlist, &context), [""; 0]);
    }
    let renamed = body.replace("module part", "module other");
    files.0.lock().unwrap().insert("va/body.inc".into(), renamed);
    assert_eq!(codes(netlist, &context).len(), 1);
    assert_eq!(codes(&netlist.replace("m part", "m other"), &context), [""; 0]);
    files.0.lock().unwrap().remove(Path::new("va/body.inc"));
    assert_eq!(codes(netlist, &context)[0], "VA003");
}

/// Files in memory, with a record of what was asked for.
#[derive(Debug, Default)]
struct Memory {
    files: HashMap<PathBuf, &'static str>,
    asked: Mutex<Vec<PathBuf>>,
}

impl NetlistFiles for Memory {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        self.asked.lock().unwrap().push(path.to_owned());
        let known = self.files.contains_key(path);
        known.then(|| path.to_owned()).ok_or_else(|| Error::from(ErrorKind::NotFound))
    }

    fn read(&self, identity: &Path) -> Result<Vec<u8>> {
        Ok(self.files[identity].as_bytes().to_vec())
    }
}

fn codes(netlist: &str, context: &LoadContext) -> Vec<&'static str> {
    let (path, text) = (PathBuf::from("main.cir"), format!("title\n{netlist}\n"));
    let loaded = load_in(path, text, &[], &Changes::default(), context);
    assert_eq!(loaded.deck.is_some(), loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    loaded.diagnostics.iter().map(|diagnostic| diagnostic.code).collect()
}

#[test]
fn every_file_comes_from_the_context() {
    let files = HashMap::from([
        (PathBuf::from("lib/a.lib"), ".lib tt\n.include b.inc\n.endl\n"),
        (PathBuf::from("lib/b.inc"), "R1 in 0 1k\n"),
        (PathBuf::from("bits.txt"), "0 0s\n1n 1s\n"),
    ]);
    let memory = Arc::new(Memory { files, ..Memory::default() });
    let context = LoadContext { files: memory.clone(), ..LoadContext::default() };
    let netlist = "V1 in 0 1\n.lib lib/a.lib tt\nA1 [d] src\n\
                   .model src d_source(input_file=\"bits.txt\")\n\
                   A2 [d] [out] dac\n.model dac dac_bridge\nR2 out 0 1k";
    assert_eq!(codes(netlist, &context), [""; 0]);
    let mut asked = memory.asked.lock().unwrap().clone();
    asked.sort();
    asked.dedup();
    assert_eq!(asked, ["bits.txt", "lib/a.lib", "lib/b.inc", "main.cir"].map(PathBuf::from));
    // A file that exists on this computer, but not in the context.
    let real =
        format!("R1 a 0 1\n.include \"{}\"", concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"));
    assert_eq!(codes(&real, &context), [code::UNREADABLE]);
    assert_eq!(codes("R1 a 0 1\n.osdi x.osdi", &context), [code::OUTSIDE_LIBRARY]);
}

#[test]
fn limits_and_cancellation_stop_the_loading() {
    let limits = LoadLimits { elements: 3, instances: 2, step_values: 5, ..LoadLimits::default() };
    let context = LoadContext { limits, ..LoadContext::default() };
    assert_eq!(codes("R1 a 0 1\nR2 a 0 1\nR3 a 0 1", &context), [""; 0]);
    assert_eq!(codes("R1 a 0 1\nR2 a 0 1\nR3 a 0 1\nR4 a 0 1", &context), [code::CIRCUIT_LIMIT]);
    let nested = ".subckt s a\nR1 a 0 1\n.ends\nx1 a s\nx2 a s\nx3 a s";
    assert_eq!(codes(nested, &context), [code::CIRCUIT_LIMIT]);
    let filter = |degree| format!("E1 a 0 laplace {{1}} = {{1/(1+s)^{degree}}}\nR1 a 0 1");
    assert_eq!(codes(&filter(1), &context), [""; 0]);
    assert_eq!(codes(&filter(3), &context), [code::CIRCUIT_LIMIT]);
    let steps = "R1 a 0 1\nR2 a 0 1\n.step r1 1 3 1\n.step r2 1 3 1";
    assert_eq!(codes(steps, &context), [code::BAD_VALUE]);

    // Functions that double the derivatives, whose cost grows with the square.
    let doubling: String =
        (1..14).map(|i| format!(".func f{i}(x)={{f{}(x)+f{0}(x+{i}*{i})}}\n", i - 1)).collect();
    let many = format!(".func f0(x)={{ddt(x)}}\n{doubling}R1 a 0 1\nB1 a 0 v={{f13(v(a))}}");
    assert_eq!(codes(&many, &LoadContext::default()), [ohmic_syntax::code::TOO_COMPLEX]);

    let context = LoadContext::default();
    context.cancel.cancel();
    assert_eq!(codes(".param a=1 b={a}\nR1 a 0 {b}", &context), [code::LOADING_STOPPED]);
}
