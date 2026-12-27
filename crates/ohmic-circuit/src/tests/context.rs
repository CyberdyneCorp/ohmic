//! What the surroundings of a netlist can forbid.

use std::collections::HashMap;
use std::io::{Error, ErrorKind, Result};
use std::path::Path;
use std::sync::{Arc, Mutex};

use super::*;
use crate::{LoadLimits, NetlistFiles};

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

    fn allows_compiled_models(&self) -> bool {
        false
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

/// Every model keeps its own copy of a file, which may be large.
#[test]
fn files_can_be_read_again_up_to_a_limit() {
    let wave = "0 1\n1 2\n";
    let files = ["a.txt", "b.txt"].map(|name| (PathBuf::from(name), wave));
    let files = Arc::new(Memory { files: files.into(), ..Memory::default() });
    let limits = LoadLimits { repeated_bytes: 2 * wave.len(), ..LoadLimits::default() };
    let context = LoadContext { files, limits, ..LoadContext::default() };
    let model = |name: &str| format!(".model {name} filesource(file=\"{name}.txt\")\n");
    let sources = |count: usize| -> String {
        let source = |i| format!("A{i} [n{i}] {}\nR{i} n{i} 0 1\n", ["a", "b"][i % 2]);
        (0..count).map(source).chain(["a", "b"].map(model)).collect()
    };
    assert_eq!(codes(&sources(3), &context), [""; 0]);
    // Another name for the same contents does not help.
    assert_eq!(codes(&sources(4), &context), [code::REJECTED_ELEMENT; 2]);
    let roomy = LoadContext { limits: LoadLimits::default(), ..context };
    assert_eq!(codes(&sources(4), &roomy), [""; 0]);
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
    let lossless = "P1 a b 0 a b 0 m\n.model m cpl c=1p 0 2p l=1n 0 1n length=1\nR1 a 0 1";
    assert_eq!(codes(lossless, &LoadContext::default()), [""; 0]);
    // It counts as the square of two conductors.
    assert_eq!(codes(lossless, &context).len(), 1);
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
