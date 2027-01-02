//! What the surroundings of a netlist can forbid.

use std::collections::HashMap;
use std::io::{Error, ErrorKind, Result};
use std::path::Path;
use std::sync::{Arc, Mutex};

use super::*;
use crate::{LoadLimits, ModelCache, NetlistFiles, verilog};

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

/// Two modules that are followed anew for each value of `k`, with many steps but few values.
fn busy(names: [&str; 2]) -> String {
    let module = |name| {
        format!(
            "module {name}(p, n);\ninout p, n;\nelectrical p, n;\nparameter integer k = 0;\n\
             real x;\nanalog begin repeat (4000) x = 1; repeat (k) x = x + V(p, n);\n\
             I(p, n) <+ x; end\nendmodule\n"
        )
    };
    format!("`include \"disciplines.vams\"\n{}", names.map(module).concat())
}

#[test]
fn all_devices_of_a_circuit_share_the_work_that_models_may_take() {
    let files = [("a.va", busy(["a1", "a2"])), ("b.va", busy(["b1", "b2"]))];
    let files = files.map(|(path, text)| (PathBuf::from(path), text));
    let files = Arc::new(Changing(Mutex::new(files.into())));
    let mut limits = LoadLimits::default();
    limits.models.values = 10_000;
    let context = LoadContext { files, limits, ..LoadContext::default() };
    let head = ".hdl a.va\n.hdl b.va\n.model a1 a1\n.model a2 a2\n.model b1 b1\nI1 0 a 1";
    let equal = format!("{head}\nN1 a 0 a1 k=1\nN2 a 0 a1 k=1\nN3 a 0 a1 k=1\nN4 a 0 a1 k=1");
    assert_eq!(codes(&equal, &context), [""; 0]);
    for third in ["a1 k=3", "a2", "b1"] {
        let context = LoadContext { models: ModelCache::default(), ..context.clone() };
        let netlist = format!("{head}\nN1 a 0 a1 k=1\nN2 a 0 a1 k=2\nN3 a 0 {third}");
        let loaded = load_in(
            "main.cir".into(),
            format!("t\n{netlist}\n"),
            &[],
            &Changes::default(),
            &context,
        );
        let [problem] = &loaded.diagnostics[..] else { panic!("{:?}", loaded.diagnostics) };
        assert_eq!(problem.code, code::REJECTED_ELEMENT);
        assert!(problem.message.starts_with("n3: the model takes too much work"), "{problem:?}");
        // Alone it would be right, but it is the element to look at.
        let line = problem.span.line_column(&loaded.sources[0].text).0;
        assert_eq!(line, 10);
    }
}

#[test]
fn building_models_stops_when_loading_is_cancelled() {
    let context = LoadContext::default();
    let library = verilog::load(Path::new("a.va"), busy(["a1", "a2"]), Vec::new(), &context);
    let mut allowance = context.allowance();
    let mut layout = ohmic_device::CircuitLayout::new();
    let card = ohmic_device::ModelCard {
        name: "m".into(),
        kind: "a1".into(),
        params: ohmic_device::ParamSet::default(),
        bin: None,
    };
    let element = ohmic_device::ElementSpec {
        name: "n1".into(),
        kind: ohmic_device::ElementKind::Outside,
        terminals: Vec::new(),
        model: Some(Arc::new(card)),
        params: ohmic_device::ParamSet::default(),
    };
    let library = library.unwrap().contents;
    let options = ohmic_device::Options::default();
    let elements = [element];
    let mut build = || {
        let built = ohmic_device::outside::ModelLibrary::build(
            &*library,
            &elements,
            &options,
            &mut layout,
            &mut allowance,
        );
        built.err().map(|error| error.to_string())
    };
    assert_eq!(build(), None);
    context.cancel.cancel();
    assert_eq!(build(), Some("cancelled".to_owned()));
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
    let (path, text) = (PathBuf::from("main.cir"), "t\nR1 a 0 1\n.osdi x.osdi\n".to_owned());
    let loaded = load_in(path, text, &[], &Changes::default(), &context);
    let found: Vec<_> = loaded.diagnostics.iter().map(|found| found.code).collect();
    assert_eq!((loaded.deck.is_some(), &found[..]), (true, &[code::NO_SOURCE][..]));
}

/// The doping of a device may be in a file, too.
#[test]
fn a_numerical_model_reads_its_doping_from_the_context() {
    let files = HashMap::from([
        (PathBuf::from("Good.dat"), "2\n0 1e18\n1 1e16\n"),
        (PathBuf::from("bad.dat"), "5\n0 1e18\n1 1e16\n"),
    ]);
    let files = Arc::new(Memory { files, ..Memory::default() });
    let context = LoadContext { files, ..LoadContext::default() };
    let netlist = |file: &str| {
        format!(
            "V1 a 0 1\nD1 a 0 m\n.model m numd level=1\n+ x.mesh w=1 n=9\n\
             + domain num=1 material=1\n+ material num=1 silicon\n\
             + doping ascii infile=\"{file}\" n.type"
        )
    };
    assert_eq!(codes(&netlist("Good.dat"), &context), [""; 0]);
    assert_eq!(codes(&netlist("bad.dat"), &context), [code::REJECTED_ELEMENT]);
    assert_eq!(codes(&netlist("none.dat"), &context), [code::UNREADABLE]);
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
    // Each model is read inside the one that is derived from it.
    let derived = |count: usize| {
        let model = |i| format!(".model m{i} ako:m{} d(n=1)\n", i - 1);
        let models: String = (1..count).map(model).collect();
        format!(".model m0 d(is=1f)\n{models}D1 a 0 m{}\nR1 a 0 1", count - 1)
    };
    assert_eq!(codes(&derived(100), &context), [""; 0]);
    assert_eq!(codes(&derived(101), &context), [code::CIRCUIT_LIMIT]);
    let filter = |degree| format!("E1 a 0 laplace {{1}} = {{1/(1+s)^{degree}}}\nR1 a 0 1");
    assert_eq!(codes(&filter(1), &context), [""; 0]);
    assert_eq!(codes(&filter(3), &context), [code::CIRCUIT_LIMIT]);
    let lossless = "P1 a b 0 a b 0 m\n.model m cpl c=1p 0 2p l=1n 0 1n length=1\nR1 a 0 1";
    assert_eq!(codes(lossless, &LoadContext::default()), [""; 0]);
    // It counts as the square of two conductors.
    assert_eq!(codes(lossless, &context).len(), 1);
    let steps = "R1 a 0 1\nR2 a 0 1\n.step r1 1 3 1\n.step r2 1 3 1";
    assert_eq!(codes(steps, &context), [code::BAD_VALUE]);

    let points: String = (0..100).map(|k| format!(", {k}, 1")).collect();
    for (copied, text) in [
        ("V1 a 0 pwl(0", points.replace(',', " ") + ")"),
        ("B1 a 0 v=table(time", points.clone() + ")"),
        ("B1 a 0 v=f(time)\n.func f(x)={table(x", points.clone() + ")}"),
        ("R1 a 0 1\nE1 b 0 table {v(a)}=(0 0)", points.replace(", ", " ")),
        ("R1 a 0 1\nA1 a b m\n.model m pwl(x_array=[-1", points.replace(',', " ") + "])"),
    ] {
        let copied = format!("{copied}{text}");
        let once = LoadLimits { table_values: 700, ..LoadLimits::default() };
        let context = LoadContext { limits: once, ..LoadContext::default() };
        let instances = |count| {
            let instances = (0..count).map(|k| format!("x{k} s\n")).collect::<String>();
            format!("{instances}.subckt s\nRa a 0 1\n{copied}\n.ends")
        };
        let is_full = |count| codes(&instances(count), &context).contains(&code::CIRCUIT_LIMIT);
        assert!(!is_full(1) && is_full(8), "{copied}: {:?}", codes(&instances(1), &context));
    }

    // Functions that double the derivatives, whose cost grows with the square.
    let doubling: String =
        (1..14).map(|i| format!(".func f{i}(x)={{f{}(x)+f{0}(x+{i}*{i})}}\n", i - 1)).collect();
    let many = format!(".func f0(x)={{ddt(x)}}\n{doubling}R1 a 0 1\nB1 a 0 v={{f13(v(a))}}");
    assert_eq!(codes(&many, &LoadContext::default()), [ohmic_syntax::code::TOO_COMPLEX]);

    let context = LoadContext::default();
    context.cancel.cancel();
    assert_eq!(codes(".param a=1 b={a}\nR1 a 0 {b}", &context), [code::LOADING_STOPPED]);
}
