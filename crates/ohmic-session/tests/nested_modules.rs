//! Modules inside modules of Verilog-A. The results must be those of the same modules as
//! elements of a netlist, and of one module that is written out by hand.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::{CancelToken, Diagnostic};
use ohmic_results::Table;
use ohmic_session::{
    AnalysisOutcome, BatchSettings, LoadContext, Loaded, NetlistFiles, PointOutcome, Session,
};

const HEAD: &str = "`include \"disciplines.vams\"\n`include \"constants.vams\"\n";

/// The file `own.va` or `own.vams`, whichever a netlist asks for.
#[derive(Debug)]
struct Memory(String);

impl NetlistFiles for Memory {
    fn locate(&self, path: &Path) -> io::Result<PathBuf> {
        let is_known = path.file_stem().is_some_and(|stem| stem == "own");
        is_known.then(|| path.to_owned()).ok_or_else(|| io::Error::from(ErrorKind::NotFound))
    }

    fn read(&self, _: &Path) -> io::Result<Vec<u8>> {
        Ok(self.0.clone().into_bytes())
    }
}

fn load(own: &str, netlist: &str) -> (Option<Session>, Loaded) {
    let files = Arc::new(Memory(format!("{HEAD}{own}")));
    let context = LoadContext { files, ..LoadContext::default() };
    let text = format!("test\n{netlist}\n.end\n");
    Session::parse_in("deck.cir".into(), text, &[], context)
}

/// The code, message and line of every diagnostic. Lines count from the end of `HEAD`.
fn problems(own: &str, netlist: &str) -> Vec<String> {
    let loaded = load(own, netlist).1;
    let show = |found: &Diagnostic| {
        let source = &loaded.sources[found.span.source.0 as usize];
        let line = found.span.line_column(&source.text).0 - 2;
        format!("{} {} {}:{line}", found.code, found.message, source.path.display())
    };
    loaded.diagnostics.iter().map(show).collect()
}

fn points(own: &str, netlist: &str) -> Vec<PointOutcome> {
    let (session, loaded) = load(own, netlist);
    let session = session.unwrap_or_else(|| panic!("{own}\n{netlist}\n{:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    session.run_all(&BatchSettings::new(&cancel)).unwrap()
}

/// Runs all analyses of a netlist with one point.
fn run(own: &str, netlist: &str) -> Vec<AnalysisOutcome> {
    let point = points(own, netlist).remove(0);
    assert!(point.error.is_none(), "{:?}", point.error);
    for outcome in &point.analyses {
        assert!(outcome.error.is_none(), "{own}\n{netlist}\n{:?}", outcome.error);
    }
    point.analyses
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let names = || table.info.variables.iter().map(|variable| variable.name.as_str());
    let at = names().position(|known| known == name);
    let at = at.unwrap_or_else(|| panic!("no {name} in {:?}", names().collect::<Vec<_>>()));
    &table.columns[at]
}

fn last(outcome: &AnalysisOutcome, name: &str) -> f64 {
    *column(&outcome.tables[0], name).last().unwrap()
}

#[track_caller]
fn assert_close(found: f64, expected: f64, tolerance: f64) {
    let is_close = (found - expected).abs() <= tolerance;
    assert!(is_close, "{found:e} is not {expected:e}");
}

/// A module without others inside. `@` stands in front of its own names, and `{v}` for its only
/// parameter.
struct Leaf {
    name: &'static str,
    /// The usual value of the parameter.
    usual: f64,
    declarations: &'static str,
    code: &'static str,
}

const LEAVES: [Leaf; 8] = [
    Leaf {
        name: "part_r",
        usual: 1e3,
        declarations: "electrical @mid;",
        code: "I(@p, @mid) <+ V(@p, @mid) / (0.5 * {v}); I(@mid, @n) <+ V(@mid, @n) / (0.5 * {v}); \
               I(@p, @n) <+ white_noise(4 * `P_K * $temperature / {v}, \"thermal\");",
    },
    Leaf {
        name: "part_c",
        usual: 1e-9,
        declarations: "",
        code: "I(@p, @n) <+ ddt({v} * V(@p, @n) * (1 + 0.05 * V(@p, @n)));",
    },
    Leaf {
        name: "part_l",
        usual: 2e-5,
        declarations: "branch (@p, @n) @coil; real @flux;",
        code: "@flux = {v} * I(@coil); V(@coil) <+ ddt(@flux) + 100 * I(@coil);",
    },
    Leaf {
        name: "part_d",
        usual: 300.0,
        declarations: "electrical @in; real @vd, @id;",
        code: "@vd = $limit(V(@p, @in), \"pnjlim\", $vt, 0.6); \
               @id = 1e-14 * (limexp(@vd / $vt) - 1) + 1e-9 * @vd; \
               I(@p, @in) <+ @id + ddt(1e-11 * @vd + 1e-9 * @id); \
               I(@in, @n) <+ V(@in, @n) / {v}; \
               I(@p, @in) <+ white_noise(2 * `P_Q * abs(@id), \"shot\") \
                   + flicker_noise(1e-16 * abs(@id), 1, \"flicker\");",
    },
    Leaf {
        name: "part_h",
        usual: 2e3,
        declarations: "thermal @hot; real @g;",
        code: "@g = 1 / ({v} * (1 + 5e-3 * Temp(@hot))); I(@p, @n) <+ @g * V(@p, @n); \
               Pwr(@hot) <+ Temp(@hot) / 500 - @g * V(@p, @n) * V(@p, @n) \
                   + ddt(1e-9 * Temp(@hot));",
    },
    Leaf {
        name: "part_f",
        usual: 3e3,
        declarations: "",
        code: "I(@p, @n) <+ laplace_nd(V(@p, @n) / {v}, '{1}, '{1, 3e-7});",
    },
    Leaf {
        name: "part_i",
        usual: 4e3,
        declarations: "electrical @mean; branch (@mean) @load;",
        code: "V(@mean) <+ idt(2e6 * (V(@p, @n) - V(@mean))); I(@p, @n) <+ V(@mean) / {v}; \
               I(@load) <+ 1e-6 * V(@load);",
    },
    Leaf {
        name: "part_g",
        usual: 5e3,
        declarations: "electrical @c;",
        code: "I(@p, @n) <+ 2e-4 * tanh(2 * V(@c, @n)) + V(@p, @n) / {v}; \
               I(@c, @n) <+ 1e-5 * V(@c, @n);",
    },
];

/// The last leaf has a third port, which may stay open.
const WITH_CONTROL: usize = 7;

impl Leaf {
    fn module(&self) -> String {
        let own = |text: &str| text.replace('@', "").replace("{v}", "v");
        let is_controlled = self.name == LEAVES[WITH_CONTROL].name;
        let ports = if is_controlled { "p, n, c" } else { "p, n" };
        format!(
            "module {}({ports}); inout {ports}; electrical p, n; parameter real v = {:e};\n\
             {}\nanalog begin {} end\nendmodule\n",
            self.name,
            self.usual,
            own(self.declarations),
            own(self.code)
        )
    }
}

/// A module of the test: its text, and what is in it.
struct Whole {
    name: String,
    text: String,
    /// For each instance of a leaf: its path, which leaf, its nodes, and what its value is
    /// for the value 1 of the parameter `k` of the module, or its value for all of them.
    parts: Vec<Part>,
}

#[derive(Clone)]
struct Part {
    path: String,
    leaf: usize,
    nodes: Vec<String>,
    value: f64,
    follows: bool,
}

/// Numbers from a seed, and the leaves that a circuit may have.
struct Random(u64, &'static [usize]);

impl Random {
    fn below(&mut self, count: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963);
        ((self.0 >> 33) as usize) % count
    }

    fn chance(&mut self) -> bool {
        self.below(2) == 0
    }

    /// Two different nodes.
    fn two<'n>(&mut self, nodes: &[&'n str]) -> [&'n str; 2] {
        let first = self.below(nodes.len());
        let second = (first + 1 + self.below(nodes.len() - 1)) % nodes.len();
        [nodes[first], nodes[second]]
    }

    fn connections(&mut self, ports: &[&str], nodes: &[&str]) -> String {
        if self.chance() {
            return nodes.join(", ");
        }
        // The names of the ports allow every order.
        let named = ports.iter().zip(nodes).rev();
        named.map(|(port, node)| format!(".{port}({node})")).collect::<Vec<_>>().join(", ")
    }

    /// A module with the ports `a`, `b` and `g`, the parameter `k`, and some of the modules
    /// `inner` in it.
    fn module(&mut self, name: String, inner: &[Whole]) -> Whole {
        let mut whole = Whole {
            text: format!(
                "module {name}(a, b, g);\ninout a, b, g; electrical a, b, g;\nparameter real k = 1;\n"
            ),
            name,
            parts: Vec::new(),
        };
        if self.chance() {
            whole.text.push_str("electrical x, y;\n");
        }
        // These keep every node away from the state that nothing holds it.
        for (at, ends) in [["a", "x"], ["x", "y"], ["y", "b"], ["y", "g"]].iter().enumerate() {
            self.leaf(&mut whole, &format!("r{at}"), 0, ends);
        }
        let nodes = ["a", "b", "g", "x", "y"];
        for at in 0..1 + self.below(3) {
            let ends = self.two(&nodes);
            let leaf = self.1[self.below(self.1.len())];
            self.leaf(&mut whole, &format!("e{at}"), leaf, &ends);
        }
        for (at, module) in inner.iter().enumerate() {
            let [first, second] = self.two(&nodes[..4]);
            let ends = [first, second, "y"];
            let factor = 0.8 + 0.1 * self.below(5) as f64;
            let list = self.connections(&["a", "b", "g"], &ends);
            let _ = writeln!(whole.text, "{} #(.k({factor:?} * k)) s{at}({list});", module.name);
            for part in &module.parts {
                let mut part = part.clone();
                part.path = format!("s{at}.{}", part.path);
                for node in &mut part.nodes {
                    let port = ["a", "b", "g"].iter().position(|port| port == node);
                    *node = port.map_or_else(|| format!("s{at}.{node}"), |at| ends[at].to_owned());
                }
                part.value *= if part.follows { factor } else { 1.0 };
                whole.parts.push(part);
            }
        }
        whole.text.push_str("endmodule\n");
        whole
    }

    /// Adds a leaf with a value from the parameter, from `defparam`, or the usual one.
    fn leaf(&mut self, whole: &mut Whole, name: &str, leaf: usize, ends: &[&str; 2]) {
        let Leaf { name: module, usual, .. } = LEAVES[leaf];
        let factor = 0.5 + 0.25 * self.below(5) as f64;
        let mut part = Part {
            path: name.to_owned(),
            leaf,
            nodes: ends.iter().map(|&end| end.to_owned()).collect(),
            value: usual * factor,
            follows: true,
        };
        let mut nodes = ends.to_vec();
        let mut ports = vec!["p", "n"];
        if leaf == WITH_CONTROL {
            // One node at two ports would be a branch from a node to itself by hand.
            if !ends.contains(&"a") && self.chance() {
                nodes.push("a");
                ports.push("c");
                part.nodes.push("a".to_owned());
            } else {
                part.nodes.push(format!("{name}.c"));
            }
        }
        let list = self.connections(&ports, &nodes);
        let value = format!("{:e} * k", usual * factor);
        let _ = match self.below(4) {
            0 => writeln!(whole.text, "{module} #({value}) {name}({list});"),
            1 => writeln!(whole.text, "{module} #(.v({value})) {name}({list});"),
            2 => writeln!(
                whole.text,
                "defparam {name}.v = {value};\n{module} #(.v(7)) {name}({list});"
            ),
            _ => {
                (part.value, part.follows) = (usual, false);
                writeln!(whole.text, "{module} {name}({list});")
            }
        };
        whole.parts.push(part);
    }
}

/// The same circuit in three ways: the files, and the lines between the nodes `in` and `out`.
struct Circuit {
    nested: String,
    flat: String,
    /// The value of each leaf follows the parameter `k`.
    parts: Vec<Part>,
    elements: String,
    top: String,
}

const K: f64 = 1.1;

fn circuit(seed: u64, leaves: &'static [usize]) -> Circuit {
    let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1, leaves);
    let leaves: String = LEAVES.iter().map(Leaf::module).collect();
    let mut nested = leaves.clone();
    let mut inner: Vec<Whole> = Vec::new();
    for level in 0..1 + random.below(3) {
        let count = if level == 0 { 2 } else { 1 };
        let made = (0..count).map(|at| random.module(format!("level{level}_{at}"), &inner));
        let made: Vec<Whole> = made.collect();
        nested.extend(made.iter().map(|module| module.text.as_str()));
        inner = made;
    }
    let mut whole = inner.remove(0);
    for part in &mut whole.parts {
        part.value *= if part.follows { K } else { 1.0 };
    }
    let mut flat = "module flat(a, b, g);\ninout a, b, g; electrical a, b, g;\n".to_owned();
    let mut code = String::new();
    let mut elements = String::new();
    let word = |path: &str| path.replace('.', "_");
    let mut nodes: Vec<&String> = whole.parts.iter().flat_map(|part| &part.nodes).collect();
    nodes.sort();
    nodes.dedup();
    for node in nodes.iter().filter(|node| !matches!(node.as_str(), "a" | "b" | "g")) {
        let _ = writeln!(flat, "electrical {};", word(node));
    }
    for part in &whole.parts {
        let leaf = &LEAVES[part.leaf];
        let own = |text: &str| {
            let mut text = text.replace("{v}", &format!("{:e}", part.value));
            for (port, node) in ["p", "n", "c"].iter().zip(&part.nodes) {
                for end in [",", ")", ";", " "] {
                    let to = format!("{}{end}", word(node));
                    text = text.replace(&format!("@{port}{end}"), &to);
                }
            }
            text.replace('@', &format!("{}_", word(&part.path)))
        };
        let declarations = if part.leaf == WITH_CONTROL { "" } else { leaf.declarations };
        let _ = writeln!(flat, "{}", own(declarations));
        let _ = writeln!(code, "{}", own(leaf.code));
        let outside = |node: &String| match node.as_str() {
            "a" => "in".to_owned(),
            "b" => "out".to_owned(),
            "g" => "0".to_owned(),
            node => word(node),
        };
        let ends: Vec<String> = part.nodes.iter().map(outside).collect();
        let _ = writeln!(
            elements,
            "N{} {} {} v={:e}",
            word(&part.path),
            ends.join(" "),
            leaf.name,
            part.value
        );
    }
    let _ = writeln!(flat, "analog begin\n{code}end\nendmodule");
    Circuit { nested, flat, elements, parts: whole.parts, top: whole.name }
}

/// The quantities of a table by names that all ways of writing the circuit share.
fn shared(table: &Table) -> BTreeMap<String, &[f64]> {
    let names = table.info.variables.iter().map(|variable| {
        let name = variable.name.replace(['#', '.'], "_").replace("(n1_", "(");
        // An element `ns1_r1` has the quantities of the instance `s1.r1`.
        let is_element = variable.name.contains('#') && !variable.name.contains("(n1#");
        let name = if is_element { name.replacen("(n", "(", 1) } else { name };
        name.replace("flow(", "").replace("))", ")")
    });
    let all = names.zip(table.columns.iter().map(|column| &column[..]));
    // The compiler numbers the unknowns of filters through the whole module, and the noise of
    // a device is that of everything in it.
    let own = ["laplace", "idt", "onoise_n"];
    all.filter(|(name, _)| !own.iter().any(|own| name.contains(own))).collect()
}

/// How far two columns are apart, relative to the largest value.
fn distance(left: &[f64], right: &[f64]) -> f64 {
    assert_eq!(left.len(), right.len());
    let largest = left.iter().fold(0.0, |most: f64, value| most.max(value.abs()));
    let pairs = left.iter().zip(right);
    pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f64::max) / largest.max(1e-12)
}

/// Compares every quantity of all analyses. Results at frequencies have their own floor.
fn compare(what: &str, left: &[AnalysisOutcome], right: &[AnalysisOutcome], tolerance: f64) {
    assert_eq!(left.len(), right.len());
    for (left, right) in left.iter().zip(right) {
        assert_eq!(left.tables.len(), right.tables.len());
        for (left, right) in left.tables.iter().zip(&right.tables) {
            let plot = &left.info.analysis;
            if matches!(*plot, "sens" | "hberror" | "pssinfo" | "pnoiseinfo") {
                continue;
            }
            let (left, right) = (shared(left), shared(right));
            assert_eq!(
                left.keys().collect::<Vec<_>>(),
                right.keys().collect::<Vec<_>>(),
                "{what}: {plot}"
            );
            for (name, values) in &left {
                let distance = distance(values, right[name]);
                assert!(distance < tolerance, "{what}: {plot}: {name} differs by {distance:e}");
            }
        }
    }
}

fn sensitivity(outcomes: &[AnalysisOutcome], name: &str) -> f64 {
    let all = outcomes.iter().flat_map(|outcome| &outcome.tables);
    let table = all.into_iter().find(|table| table.info.analysis == "sens").unwrap();
    column(table, name)[0]
}

fn check(seed: u64, leaves: &'static [usize], analyses: &str) {
    let circuit = circuit(seed, leaves);
    let around =
        format!("V1 in 0 dc 0.8 ac 1 sin(0.8 0.4 1meg)\nRL out 0 3k\nCL out 0 100p\n{analyses}");
    let models: String = LEAVES
        .iter()
        .fold(String::new(), |all, leaf| all + &format!(".model {0} {0}\n", leaf.name));
    let top = &circuit.top;
    let inside = format!(".hdl own.va\n.model m {top}\nN1 in out 0 m k={K:e}\n{around}");
    let flat = format!(".hdl own.va\n.model m flat\nN1 in out 0 m\n{around}");
    let apart = format!(".hdl own.va\n{models}{}{around}", circuit.elements);
    let mixed = format!(".hdl own.vams\nN1 in out 0 {top} k={K:e}\n{around}");
    let found = run(&circuit.nested, &inside);
    compare(&format!("{seed}, by hand"), &found, &run(&circuit.flat, &flat), 2e-5);
    let elements = run(&circuit.nested, &apart);
    compare(&format!("{seed}, elements"), &found, &elements, 2e-5);
    compare(&format!("{seed}, .vams"), &found, &run(&circuit.nested, &mixed), 2e-5);
    if analyses.contains(".sens") {
        let follows = circuit.parts.iter().filter(|part| part.follows);
        let slopes = follows.map(|part| {
            let name = format!("n{}_v", part.path.replace('.', "_"));
            sensitivity(&elements, &name) * part.value / K
        });
        let (sum, found) = (slopes.sum::<f64>(), sensitivity(&found, "n1_k"));
        assert!((sum - found).abs() < 1e-6 * found.abs().max(1e-6), "{seed}: {found} {sum}");
    }
}

#[test]
fn random_hierarchies_are_the_same_as_their_parts() {
    for seed in 0..12 {
        check(
            seed,
            &[1, 2, 3, 4, 5, 6, 7],
            ".op\n.dc V1 0 1 0.25\n.ac dec 3 1k 100meg\n.noise v(out) V1 dec 2 1k 100meg\n\
             .sens v(out)\n.tran 20n 3u\n.tf v(out) V1\n",
        );
    }
}

#[test]
fn random_hierarchies_have_the_same_periodic_states() {
    for seed in 100..106 {
        check(
            seed,
            &[1, 2, 3, 4, 5, 6, 7],
            ".hb 1meg 7\n.pss 1meg 2u out 32 5\n\
             .pnoise v(out) V1 dec 1 10k 100k fund=1meg settle=2u\n",
        );
    }
}

/// The equation of an integral has terms of 1e6 V/s. Their rounding errors must not reach the
/// node beside it, which carries no current.
#[test]
fn harmonic_balance_takes_several_integrators() {
    let own = "module slow(p, n); inout p, n; electrical p, n, mean;\n\
         analog begin V(mean) <+ idt(2e6 * (V(p, n) - V(mean))); I(p, n) <+ V(mean) / 4k; end\n\
         endmodule\nmodule top(a, b); inout a, b; electrical a, b; ground g; electrical g;\n\
         slow x(a, b); slow y(b, g); endmodule\n";
    let rest = "V1 a 0 sin(0.8 0.4 1meg) ac 0.4\nR1 a b 1k\nRL b 0 3k\nCL b 0 100p\n\
                .hb 1meg 3\n.ac lin 1 1meg 1meg";
    for outcomes in both(own, "top", "a b", rest) {
        assert!(outcomes[0].error.is_none(), "{:?}", outcomes[0].error);
        // A linear circuit has the amplitude of its small signal.
        let ac = &column(&outcomes[1].tables[0], "v(b)")[..2];
        let is_spectrum = |table: &&Table| table.info.analysis == "hb";
        let table = outcomes[0].tables.iter().find(is_spectrum).unwrap();
        let found = column(table, "v(b)");
        assert_close(f64::hypot(found[2], found[3]), f64::hypot(ac[0], ac[1]), 1e-9);
    }
}

/// Runs the same file as Verilog-A and as Verilog-AMS. A `.vams` file needs no `.model`, and
/// a netlist cannot change its parameters later.
fn both(own: &str, module: &str, nodes: &str, rest: &str) -> [Vec<AnalysisOutcome>; 2] {
    [
        run(own, &format!(".hdl own.va\n.model top {module}\nN1 {nodes} top\n{rest}")),
        run(own, &format!(".hdl own.vams\nN1 {nodes} {module}\n{rest}")),
    ]
}

const RESISTOR: &str = "module r1(p, n); inout p, n; electrical p, n; parameter real r = 1k;\n\
     analog I(p, n) <+ V(p, n) / r;\nendmodule\n";

#[test]
fn inner_modules_know_what_they_were_given() {
    let own = format!(
        "{RESISTOR}module asks(p, n, c); inout p, n, c; electrical p, n, c;\n\
         parameter real a = 1; aliasparam also = a; parameter real b = 2;\n\
         real given;\n\
         analog function real twice; input x; real x; twice = 2 * x; endfunction\n\
         analog begin : named\n real given_too; given_too = 0;\n\
          if ($param_given(a)) given_too = 1; if ($param_given(b)) given_too = given_too + 10;\n\
          given = given_too + ($port_connected(c) ? 100 : 0);\n\
          V(p, n) <+ twice(given) + a / 1000; I(c) <+ V(c) - 1;\n end\nendmodule\n\
         module top(o); inout o; electrical o; ground g; electrical g;\n\
         asks #(.also(3)) x1(o, m1); asks #(.b(4)) x2(m1, m2, m2); asks x3(m2, m3, );\n\
         defparam x3.also = 5;\n asks #(6, 7) x4(m3, g, m1); r1 load(m1, g);\nendmodule\n"
    );
    // The `.vams` files know no `aliasparam`.
    let plain = own.replace("aliasparam also = a;", "").replace("also", "a");
    let [_, mixed] = both(&plain, "top", "o", "R1 o 0 1k\n.op");
    let nested = run(&own, ".hdl own.va\n.model top top\nN1 o top\nR1 o 0 1k\n.op");
    for outcomes in [nested, mixed] {
        let step = |high: &str, low: &str| last(&outcomes[0], high) - last(&outcomes[0], low);
        assert_close(step("v(o)", "v(n1#m1)"), 2.003, 1e-9);
        assert_close(step("v(n1#m1)", "v(n1#m2)"), 220.001, 1e-6);
        assert_close(step("v(n1#m2)", "v(n1#m3)"), 2.005, 1e-9);
        assert_close(last(&outcomes[0], "v(n1#m3)"), 222.006, 1e-6);
        // An open port has a node of its own.
        assert_close(last(&outcomes[0], "v(n1#x1.c)"), 1.0, 1e-9);
        assert_close(last(&outcomes[0], "v(n1#x3.c)"), 1.0, 1e-9);
    }
}

/// Messages say which of several equal parts they are from.
#[test]
fn messages_name_the_inner_instance() {
    let own = "module leaf(p, n); inout p, n; electrical p, n;\n\
         analog begin I(p, n) <+ V(p, n) / 1k; @(initial_step) $strobe(\"<%m> 100%%\"); end\nendmodule\n\
         module pair(p, n); inout p, n; electrical p, n; leaf a(p, m); leaf b(m, n); endmodule\n\
         module top(p, n); inout p, n; electrical p, n; pair x(p, n); leaf y(p, n);\n\
         analog @(initial_step) $strobe(\"<%m>\");\nendmodule\n";
    for deck in [".hdl own.va\n.model top top\nN1 a 0 top", ".hdl own.vams\nN1 a 0 top"] {
        let outcomes = run(own, &format!("{deck}\nV1 a 0 1\n.op"));
        let mut told = outcomes[0].texts.clone();
        told.sort();
        assert_eq!(told, ["<n1.x.a> 100%", "<n1.x.b> 100%", "<n1.y> 100%", "<n1>"], "{deck}");
    }
}

/// `tail` has its three ports at one node and at ground.
#[test]
fn ports_may_share_a_node() {
    let own = format!(
        "{RESISTOR}module tail(a, b, c); inout a, b, c; electrical a, b, c;\n\
         analog begin I(a, b) <+ V(a, b) / 10 + 1m; I(b, c) <+ V(b, c) / 1k + ddt(1n * V(b, c)); end\n\
         endmodule\nmodule top(p, n); inout p, n; electrical p, n; ground gnd; electrical gnd;\n\
         tail t1(p, p, n); tail t2(.a(n), .b(gnd), .c(gnd)); r1 #(500) load(p, n);\nendmodule\n"
    );
    let deck = ".hdl own.va\n.model top top\nN1 a b top\nI1 0 a 3m ac 1\nR1 b 0 10\n\
                .op\n.ac lin 1 1meg 1meg";
    let outcomes = run(&own, deck);
    // The 10 ohm and the 1 mA of `t2` lie between `b` and ground, those of `t1` in a loop.
    assert_close(last(&outcomes[0], "v(b)"), 0.01, 1e-9);
    assert_close(last(&outcomes[0], "v(a)"), 0.01 + 3e-3 / (1e-3 + 1.0 / 500.0), 1e-9);
    // The parts of a complex number follow each other.
    let [real, imaginary] = column(&outcomes[1].tables[0], "v(a)")[..] else { panic!() };
    let (g, b) = (3e-3, 1e-9 * std::f64::consts::TAU * 1e6);
    let size = f64::hypot(g, b).powi(2);
    assert_close(real, g / size + 5.0, 1e-9 * real.abs());
    assert_close(imaginary, -b / size, 1e-9 * imaginary.abs());
}

#[test]
fn delays_and_inner_events_work() {
    let own = "module late(a, y); inout a, y; electrical a, y; parameter real td = 1u;\n\
         real level;\n\
         analog begin @(initial_step) level = 0; @(cross(V(a) - 0.5, 1)) level = 2;\n\
          V(y) <+ absdelay(V(a), td) + transition(level, 0, 10n); end\nendmodule\n\
         module top(a, y); inout a, y; electrical a, y; parameter real td = 1u;\n\
         late #(.td(td / 2)) x1(a, m), x2(m, y);\nendmodule\n";
    let source = "V1 a 0 pwl(0 0 1u 1)\nR1 y 0 1k\n.tran 10n 3u\n";
    let [nested, mixed] = both(own, "top", "a y", source);
    for outcomes in [&nested, &mixed] {
        assert_close(last(&outcomes[0], "v(n1#m)"), 3.0, 1e-6);
        assert_close(last(&outcomes[0], "v(y)"), 5.0, 1e-6);
    }
    // Harmonic balance knows delays, also in modules inside others.
    let line = "module late(a, y); inout a, y; electrical a, y; analog V(y) <+ absdelay(V(a), 250n);\n\
         endmodule\nmodule top(a, y); inout a, y; electrical a, y; late x1(a, m), x2(m, y);\nendmodule\n";
    let source = "V1 a 0 sin(0 1 1meg)\nR1 y 0 1k\n.hb 1meg 2\n";
    for outcomes in both(line, "top", "a y", source) {
        let waves = &outcomes[0].tables[1];
        let (there, here) = (column(waves, "v(y)"), column(waves, "v(a)"));
        there.iter().zip(here).for_each(|(there, here)| assert_close(*there, -here, 1e-9));
    }
}

const LADDER: &str = "module c1(p, n); inout p, n; electrical p, n; parameter real c = 1n;\n\
     analog I(p, n) <+ ddt(c * V(p, n));\nendmodule\n\
     module rc(a, b, g); inout a, b, g; electrical a, b, g; parameter real k = 1 from (0:10];\n\
     r1 #(.r(k * 1k)) up(a, b); c1 down(b, g);\nendmodule\n\
     module top(a, b, g); inout a, b, g; electrical a, b, g; parameter real k = 1;\n\
     rc #(.k(k)) s1(a, m, g); rc #(.k(k)) s2(m, b, g);\nendmodule\n";

#[test]
fn poles_sweeps_and_copies_work() {
    let own = format!("{RESISTOR}{LADDER}");
    let deck = |rest: &str| {
        format!(
            ".hdl own.va\n.model top top\n.param k=2\nN1 a b 0 top k={{k}}\nV1 a 0 1 ac 1\n{rest}"
        )
    };
    // Two equal sections: the poles are -(3 ± sqrt 5) / 2 / (r c).
    let found = run(&own, &deck(".pz a 0 b 0 vol pol"));
    let table = &found[0].tables[0];
    let mut poles: Vec<f64> = table.columns.iter().map(|column| column[0]).collect();
    poles.retain(|value| *value < 0.0);
    poles.sort_by(f64::total_cmp);
    for (pole, size) in poles.iter().zip([5.0_f64.sqrt(), -5.0_f64.sqrt()]) {
        assert_close(pole / (-(3.0 + size) / 2.0 / 2e-6), 1.0, 1e-9);
    }
    assert_eq!(poles.len(), 2);
    // A sweep changes the inner parameters, and `m` everything inside.
    let points = points(&own, &deck("R1 b 0 1k\n.step param k 1 3 1\n.op"));
    for (point, k) in points.iter().zip([1.0, 2.0, 3.0]) {
        assert_close(last(&point.analyses[0], "v(b)"), 1.0 / (1.0 + 2.0 * k), 1e-9);
    }
    let copies = deck("R1 b 0 1k\n.op").replace("k={k}", "k=1 m=2");
    assert_close(last(&run(&own, &copies)[0], "v(b)"), 0.5, 1e-9);
    // A bound of an inner parameter holds for the value that it gets.
    let point = load(&own, &deck("R1 b 0 1k\n.op").replace("k={k}", "k=11"));
    let messages: Vec<&str> = point.1.diagnostics.iter().map(|found| &*found.message).collect();
    assert!(messages.iter().any(|text| text.contains("`s1.k`")), "{messages:?}");
}

#[test]
fn mistakes_in_hierarchies_are_explained() {
    let top = |body: &str| {
        format!("{RESISTOR}module top(a, b);\ninout a, b; electrical a, b;\n{body}\nendmodule\n")
    };
    let netlist = ".hdl own.va\nR1 a 0 1\n.op";
    for (body, expected) in [
        ("r2 x(a, b);", "VA008 there is no module `r2` in this file own.va:6"),
        ("r1 x(a, b, a);", "VA012 `r1` has 2 ports, and 3 are given own.va:6"),
        ("r1 x(.p(a), .q(b));", "VA012 `r1` has no port `q` own.va:6"),
        ("r1 x(.p(a), .p(b));", "VA012 the port `p` is given twice own.va:6"),
        ("r1 #(1, 2) x(a, b);", "VA012 `r1` has 1 parameters, and 2 are given own.va:6"),
        ("r1 #(.q(1)) x(a, b);", "VA012 `r1` has no parameter `q` own.va:6"),
        ("r1 #(.r(q)) x(a, b);", "VA008 there is no `q` here own.va:6"),
        ("r1 a(a, b);", "VA009 `a` is declared twice own.va:6"),
        ("r1 x(a, b); r1 x(a, b);", "VA009 `x` is declared twice own.va:6"),
        ("real q; r1 x(a, q);", "VA010 `q` is no node own.va:6"),
        (
            "thermal q; r1 x(a, q);",
            "VA014 the port `n` of `r1` is `electrical`, and `q` is `thermal` own.va:6",
        ),
        ("top x(a, b);", "VA013 the module `top` lies in itself own.va:6"),
        (
            "r1 x(a, b);\ndefparam x.q = 1;",
            "VA008 `defparam` finds no parameter `x.q` in an instance own.va:7",
        ),
        ("r1 x [1:0](a, b);", "VA007 an array of modules is not supported own.va:6"),
        ("r1 x({a, b}, b);", "VA007 a vector of nodes is not supported own.va:6"),
        (
            "r1 #(.$mfactor(2)) x(a, b);",
            "VA007 `$mfactor` of a module inside a module is not supported own.va:6",
        ),
        ("generate r1 x(a, b); endgenerate", "VA007 `generate` is not supported own.va:6"),
        (
            "inner x(a, b); endmodule\nmodule inner(p, n); inout p, n; electrical p, n; real i; analog i = I(<p>);",
            "VA007 the flow through a port of a module inside a module is not supported own.va:7",
        ),
        // The mistake of a module is told once, and with its own names.
        (
            "inner x(a, b), y(a, b); endmodule\nmodule inner(p, n); inout p, n; electrical p, n; analog I(p) <+ q;",
            "VA008 there is no `q` here own.va:7",
        ),
    ] {
        assert_eq!(problems(&top(body), netlist), [expected], "{body}");
    }
    let warned = problems(&top("r1 x(a, m); r1 y(a, b);"), netlist);
    assert_eq!(
        warned,
        ["VA101 nothing declares `m`, and only one port is connected to it own.va:6"]
    );
}

#[test]
fn deep_and_large_hierarchies_end() {
    let chain = |count: usize, copies: usize| {
        let mut text = RESISTOR.replace("r1", "m0");
        for level in 1..=count {
            let _ = writeln!(text, "module m{level}(p, n); inout p, n; electrical p, n;");
            for copy in 0..copies {
                let _ = writeln!(text, "m{} x{copy}(p, n);", level - 1);
            }
            text.push_str("endmodule\n");
        }
        text
    };
    let netlist = |level: usize| format!(".hdl own.va\n.model t m{level}\nN1 a 0 t\nI1 0 a 1\n.op");
    let deep = run(&chain(49, 1), &netlist(49));
    assert_close(last(&deep[0], "v(a)"), 1e3, 1e-6);
    let found = problems(&chain(50, 1), &netlist(50));
    assert!(found[0].starts_with("VA005 modules lie in each other more than 50 deep"), "{found:?}");
    // Every level doubles the number of parts.
    let start = std::time::Instant::now();
    let found = problems(&chain(40, 2), &netlist(40));
    assert!(found[0].starts_with("VA005 the modules inside each other are too large"), "{found:?}");
    assert!(start.elapsed() < std::time::Duration::from_secs(10), "{:?}", start.elapsed());
    // Few names with much code. The message shows an instance and not the code inside it.
    let more = "I(p, n) <+ 0 * V(p, n);\n".repeat(1000);
    let long = format!("V(p, n) / r;\nanalog begin\n{more}end\n");
    let own = chain(12, 2).replace("V(p, n) / r;\n", &long);
    let found = problems(&own, &netlist(12));
    let line = found[0].strip_prefix("VA005 the modules inside each other are too large own.va:");
    let line = line.unwrap_or_else(|| panic!("{found:?}"));
    let line = own.lines().nth(line.parse::<usize>().unwrap() - 1).unwrap();
    assert!(line.contains(" x0(") || line.contains(" x1("), "{line:.60}");
}

/// Files of Verilog-AMS with digital parts say what is wrong with them for these analyses.
#[test]
fn digital_parts_have_no_periodic_state() {
    let own = format!(
        "`timescale 1ns/1ps\n{RESISTOR}module top(a); inout a; electrical a; reg d;\n\
         r1 x(a, m); r1 y(m, a);\ninitial #5 d = 1;\nendmodule\n"
    );
    let netlist = ".hdl own.vams\nN1 a top\nV1 a 0 sin(0 1 1meg)\n.hb 1meg 3";
    let outcome = points(&own, netlist).remove(0).analyses.remove(0);
    let message = outcome.error.unwrap().to_string();
    assert!(message.contains("digital parts") && message.contains("`.tran` does"), "{message}");
}
