//! Random netlists in Verilog against the same in SPICE, and files with damage.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stdout,
    reason = "a test fails by panicking and tells how much it did"
)]

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use ohmic_base::SourceId;
use ohmic_circuit::{Changes, LoadContext, Parsed, SourceFile};
use ohmic_lvs::{Netlist, Rules, Verdict, compare, read_verilog};

const CELLS: &str = "* cells
.subckt inv A Y VDD VSS
M1 Y A VSS VSS nch w=1u l=0.15u
M2 Y A VDD VDD pch w=2u l=0.15u
.ends
.subckt nand2 A B Y VDD VSS
M1 Y A n VSS nch w=2u l=0.15u
M2 n B VSS VSS nch w=3u l=0.15u
M3 Y A VDD VDD pch w=2u l=0.15u
M4 Y B VDD VDD pch w=2u l=0.15u
.ends
.subckt latch D<1> D<0> Q[0] Q[1] G VDD VSS
M1 Q[0] G D<0> VSS nch w=1u l=0.15u
M2 Q[1] G D<1> VSS nch w=1.5u l=0.15u
.ends
";
const STUBS: &str = "module latch(G,D,Q); input G; input [1:0] D; output [0:1] Q; endmodule";
const RULES: &str = ".supply vdd vdd constant=1\n.supply vss vss constant=0\n";

/// Numbers that look random and are the same each time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % count
    }

    fn one_in(&mut self, count: usize) -> bool {
        self.below(count) == 0
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Bit {
    /// A vector of the module, and the number of a wire in it.
    Net(usize, usize),
    Level(bool),
    Open,
}

/// Wires with a name. The first ones of a module are its ports.
#[derive(Clone)]
struct Vector {
    name: String,
    /// Nothing for a single wire.
    range: Option<(usize, usize)>,
}

impl Vector {
    fn width(&self) -> usize {
        self.range.map_or(1, |(left, right)| left.abs_diff(right) + 1)
    }

    /// The number of a bit, which counts from the left.
    fn index(&self, at: usize) -> usize {
        self.range.map_or(0, |(left, right)| if left >= right { left - at } else { left + at })
    }

    /// The name of the one wire in Verilog, where capital letters are others.
    fn verilog(&self, at: usize) -> String {
        match self.range {
            None => escaped(&self.name),
            Some(_) => format!("{}[{}]", escaped(&self.name), self.index(at)),
        }
    }

    fn spice(&self, at: usize, dice: &mut Dice) -> String {
        // SPICE does not know capital letters.
        let name = self.name.replace('W', "upper_");
        match self.range {
            None => name,
            Some(_) if dice.one_in(3) => format!("{name}<{}>", self.index(at)),
            Some(_) => format!("{name}[{}]", self.index(at)),
        }
    }
}

fn escaped(name: &str) -> String {
    if name.contains('.') { format!("\\{name} ") } else { name.to_owned() }
}

#[derive(Clone)]
struct Instance {
    /// Cells are behind the modules.
    target: usize,
    /// For each port its bits, the leftmost first.
    pins: Vec<Vec<Bit>>,
}

#[derive(Clone)]
struct Module {
    ports: usize,
    vectors: Vec<Vector>,
    instances: Vec<Instance>,
}

/// The ports of the cells in Verilog, and the names of their bits in SPICE in its order.
type Cell = (&'static str, &'static [(&'static str, usize)], &'static [(usize, usize)]);
const LIBRARY: [Cell; 3] = [
    ("inv", &[("A", 1), ("Y", 1)], &[(0, 0), (1, 0)]),
    ("nand2", &[("A", 1), ("B", 1), ("Y", 1)], &[(0, 0), (1, 0), (2, 0)]),
    ("latch", &[("G", 1), ("D", 2), ("Q", 2)], &[(1, 0), (1, 1), (2, 0), (2, 1), (0, 0)]),
];

fn vector(name: String, dice: &mut Dice) -> Vector {
    let (low, width) = (dice.below(3), 1 + dice.below(4));
    let range = match dice.below(3) {
        0 => Some((low + width - 1, low)),
        1 => Some((low, low + width - 1)),
        _ => None,
    };
    Vector { name, range }
}

fn random_bit(module: &Module, dice: &mut Dice) -> Bit {
    match dice.below(24) {
        0 => Bit::Level(false),
        1 => Bit::Level(true),
        2 => Bit::Open,
        _ => {
            let vector = dice.below(module.vectors.len());
            Bit::Net(vector, dice.below(module.vectors[vector].width()))
        }
    }
}

/// The modules of a design. Each one uses those before it, and the last one is the top.
fn design(dice: &mut Dice) -> Vec<Module> {
    let mut modules: Vec<Module> = Vec::new();
    let count = 1 + dice.below(3);
    for number in 0..count {
        let ports = 2 + dice.below(3);
        let mut vectors: Vec<Vector> =
            (0..ports).map(|at| vector(format!("p{at}"), dice)).collect();
        for at in 0..1 + dice.below(4) {
            let name = ["w", "W", "x1.w", "n"][dice.below(4)];
            vectors.push(vector(format!("{name}{at}"), dice));
        }
        let mut module = Module { ports, vectors, instances: Vec::new() };
        for at in 0..1 + dice.below(5) {
            // Every module uses the one before, so that none is left over.
            let is_first = at == 0 && number > 0;
            let target = if is_first { number - 1 } else { dice.below(number + 2 * LIBRARY.len()) };
            let target = if target < number { target } else { 100 + (target - number) % 3 };
            let widths: Vec<usize> = if target < number {
                modules[target].vectors[..modules[target].ports].iter().map(Vector::width).collect()
            } else {
                LIBRARY[target - 100].1.iter().map(|(_, width)| *width).collect()
            };
            let pins = widths.iter().map(|&width| {
                let whole = module.vectors.iter().position(|v| v.width() == width);
                match whole.filter(|_| dice.one_in(3)) {
                    Some(vector) => (0..width).map(|bit| Bit::Net(vector, bit)).collect(),
                    None => (0..width).map(|_| random_bit(&module, dice)).collect(),
                }
            });
            let pins = pins.collect();
            module.instances.push(Instance { target, pins });
        }
        modules.push(module);
    }
    modules
}

fn name(target: usize, count: usize) -> String {
    match target.checked_sub(100) {
        Some(cell) => LIBRARY[cell].0.to_owned(),
        None if target + 1 == count => "top".to_owned(),
        None => format!("m{target}"),
    }
}

fn spice(modules: &[Module], dice: &mut Dice) -> String {
    let mut out = format!("* netlist\n{}", CELLS.trim_start_matches("* cells\n"));
    for (number, module) in modules.iter().enumerate() {
        let _ = write!(out, ".subckt {}", name(number, modules.len()));
        let spelled: Vec<Vec<String>> = module
            .vectors
            .iter()
            .map(|vector| (0..vector.width()).map(|at| vector.spice(at, dice)).collect())
            .collect();
        for port in &spelled[..module.ports] {
            let _ = write!(out, " {}", port.join(" "));
        }
        out.push_str(" vdd vss\n");
        let mut open = 0;
        for (at, instance) in module.instances.iter().enumerate() {
            let _ = write!(out, "X{at}");
            let bits: Vec<Bit> = match instance.target.checked_sub(100) {
                Some(cell) => LIBRARY[cell].2.iter().map(|&(p, b)| instance.pins[p][b]).collect(),
                None => instance.pins.concat(),
            };
            // `D<1> D<0>` has the leftmost bit first, and so has `Q[0] Q[1]` of the stub.
            for bit in bits {
                out.push(' ');
                match bit {
                    Bit::Net(vector, at) => out.push_str(&spelled[vector][at]),
                    Bit::Level(level) => out.push_str(if level { "vdd" } else { "vss" }),
                    Bit::Open => {
                        open += 1;
                        let _ = write!(out, "open{open}");
                    }
                }
            }
            let _ = writeln!(out, " vdd vss {}", name(instance.target, modules.len()));
        }
        out.push_str(".ends\n");
    }
    out
}

/// An expression for some bits: whole vectors, slices, bits and constants.
fn expression(module: &Module, bits: &[Bit], dice: &mut Dice) -> String {
    let mut parts = Vec::new();
    let mut at = 0;
    while at < bits.len() {
        let Bit::Net(vector, first) = bits[at] else {
            let bit = match bits[at] {
                Bit::Level(true) => ["1'b1", "1'h1"][dice.below(2)],
                Bit::Level(false) => ["1'b0", "1'd0"][dice.below(2)],
                _ => "1'bz",
            };
            parts.push(bit.to_owned());
            at += 1;
            continue;
        };
        let is_next = |count: usize| bits.get(at + count) == Some(&Bit::Net(vector, first + count));
        let count = if dice.one_in(3) { 1 } else { (1..).find(|&count| !is_next(count)).unwrap() };
        let known = &module.vectors[vector];
        parts.push(if count == known.width() && dice.one_in(2) {
            escaped(&known.name)
        } else if count == 1 {
            known.verilog(first)
        } else {
            let (left, right) = (known.index(first), known.index(first + count - 1));
            format!("{}[{left}:{right}]", escaped(&known.name))
        });
        at += count;
    }
    if parts.len() == 1 && dice.below(4) > 0 {
        parts.remove(0)
    } else {
        format!("{{{}}}", parts.join(", "))
    }
}

fn verilog(modules: &[Module], dice: &mut Dice) -> String {
    let mut out = String::from("// netlist\n`timescale 1ns/1ps\n");
    // The order of modules in a file means nothing.
    let mut order: Vec<usize> = (0..modules.len()).collect();
    if dice.one_in(2) {
        order.reverse();
    }
    for number in order {
        let module = &modules[number];
        let range = |vector: &Vector| {
            vector.range.map_or_else(String::new, |(left, right)| format!("[{left}:{right}] "))
        };
        let (ports, wires) = module.vectors.split_at(module.ports);
        let way = ["input", "output", "inout"][dice.below(3)];
        let listed: Vec<String> = ports
            .iter()
            .map(|port| format!("{way} {}{}", range(port), escaped(&port.name)))
            .collect();
        let name = self::name(number, modules.len());
        if dice.one_in(2) {
            let _ = writeln!(out, "module {name}({});", listed.join(", "));
        } else {
            let names: Vec<String> = ports.iter().map(|port| escaped(&port.name)).collect();
            let _ = writeln!(out, "module {name}({});\n{};", names.join(", "), listed.join("; "));
        }
        for wire in wires {
            let _ = writeln!(out, " wire {}{};", range(wire), escaped(&wire.name));
        }
        let mut last = String::new();
        for (at, instance) in module.instances.iter().enumerate() {
            let target = self::name(instance.target, modules.len());
            let names: Vec<String> = match instance.target.checked_sub(100) {
                Some(cell) => LIBRARY[cell].1.iter().map(|(name, _)| (*name).to_owned()).collect(),
                None => {
                    let called = &modules[instance.target];
                    called.vectors[..called.ports].iter().map(|port| escaped(&port.name)).collect()
                }
            };
            // Only modules and the cell with an empty module have an order that a file tells.
            let is_ordered = dice.one_in(3) && !matches!(instance.target, 100 | 101);
            let mut pins: Vec<String> = Vec::new();
            for (pin, (name, bits)) in names.iter().zip(&instance.pins).enumerate() {
                let is_open = bits.iter().all(|bit| *bit == Bit::Open);
                let mut value = expression(module, bits, dice);
                if is_open && dice.one_in(2) {
                    value.clear();
                } else if dice.one_in(6) && !value.contains("'bz") {
                    let wire = format!("alias_{at}_{pin}");
                    let width = bits.len() - 1;
                    let _ = writeln!(out, " wire [{width}:0] {wire};");
                    let _ = writeln!(last, " assign {wire} = {value};");
                    value = wire;
                }
                pins.push(if is_ordered { value } else { format!(".{name}({value})") });
            }
            if !is_ordered && dice.one_in(2) {
                pins.reverse();
            }
            let _ = writeln!(out, " {target} u{at} ({});", pins.join(", "));
        }
        let _ = writeln!(out, "{last}endmodule");
    }
    out
}

/// Changes one thing of a design, which can also leave it the same circuit.
fn spoil(modules: &mut [Module], dice: &mut Dice) {
    let number = dice.below(modules.len());
    let module = &mut modules[number];
    let at = dice.below(module.instances.len());
    let pin = dice.below(module.instances[at].pins.len());
    let bit = dice.below(module.instances[at].pins[pin].len());
    match dice.below(4) {
        0 => module.instances[at].pins[pin].reverse(),
        1 if module.instances.len() > 1 => {
            module.instances.remove(at);
        }
        2 => {
            let other = dice.below(module.instances.len());
            let moved = module.instances[other].pins[0][0];
            let old = std::mem::replace(&mut module.instances[at].pins[pin][bit], moved);
            module.instances[other].pins[0][0] = old;
        }
        _ => module.instances[at].pins[pin][bit] = random_bit(module, dice),
    }
}

fn parsed(text: String) -> Parsed {
    Parsed::read("net.spice".into(), text, &Changes::default(), &LoadContext::default())
}

fn rules() -> Rules {
    let mut rules = Rules::default();
    assert_eq!(rules.read(SourceId(0), RULES), []);
    rules
}

fn file(name: &str, text: &str) -> SourceFile {
    SourceFile { path: name.into(), text: text.into() }
}

/// How many cases to try. Set `LVS_CASES` for more.
fn cases(usual: usize) -> usize {
    std::env::var("LVS_CASES").ok().and_then(|count| count.parse().ok()).unwrap_or(usual)
}

#[test]
fn verilog_and_spice_have_the_same_verdict() {
    let (rules, context) = (rules(), LoadContext::default());
    let libraries = [file("cells.spice", CELLS), file("latch.v", STUBS)];
    let (mut same, mut different) = (0, 0);
    for case in 0..cases(1500) {
        let mut dice = Dice(0x9E37_79B9_7F4A_7C15 ^ (case as u64 + 1).wrapping_mul(0x2545_F491));
        for _ in 0..8 {
            dice.below(2);
        }
        let meant = design(&mut dice);
        let mut drawn = meant.clone();
        for _ in 0..dice.below(3) {
            spoil(&mut drawn, &mut dice);
        }
        let layout = parsed(spice(&drawn, &mut dice));
        let text = spice(&meant, &mut dice);
        let code = verilog(&meant, &mut dice);
        let in_spice = parsed(text.clone());
        let found = read_verilog(file("top.v", &code), &libraries, &rules, &context);
        let found = found.unwrap_or_else(|wrong| panic!("case {case}\n{code}\n{:#?}", wrong.found));
        let layout = Netlist::new(&layout, Some("top"));
        let in_spice = compare([layout, Netlist::new(&in_spice, Some("top"))], &rules).unwrap();
        let schematic = Netlist::new(&found.parsed, Some("top")).with_origin(&found.origin);
        let in_verilog = compare([layout, schematic], &rules).unwrap();
        assert_eq!(in_verilog.verdict, in_spice.verdict, "case {case}\n{text}\n{code}");
        assert_eq!(in_verilog.nets, in_spice.nets, "case {case}\n{text}\n{code}");
        assert_eq!(in_verilog.classes, in_spice.classes, "case {case}\n{text}\n{code}");
        if in_spice.verdict == Verdict::Match {
            same += 1;
        } else {
            different += 1;
        }
    }
    assert!(same * 5 > different && different * 5 > same, "{same} {different}");
    println!("{same} match, {different} differ");
}

/// Files that are cut or altered give errors or another circuit, and never end the program.
#[test]
fn damaged_files_are_read_to_an_end() {
    const SIGNS: &[u8] = b"()[]{};:,.'\\`#*/=\"$ \n0123xzmodule";
    let (rules, context) = (rules(), LoadContext::default());
    let libraries = [file("cells.spice", CELLS), file("latch.v", STUBS)];
    let start = Instant::now();
    let (mut good, mut bad) = (0, 0);
    for case in 0..cases(1500) {
        let mut dice = Dice(0xD1B5_4A32_D192_ED03 ^ (case as u64 + 1).wrapping_mul(0x9E37_79B9));
        let mut text = verilog(&design(&mut dice), &mut dice).into_bytes();
        for _ in 0..1 + dice.below(4) {
            let at = dice.below(text.len().max(1));
            let end = (at + dice.below(40)).min(text.len());
            match dice.below(5) {
                0 => text.truncate(at),
                1 => drop(text.drain(at..end)),
                2 => text.insert(at, SIGNS[dice.below(SIGNS.len())]),
                3 => {
                    let copy = text[at..end].to_vec();
                    let to = dice.below(text.len().max(1));
                    text.splice(to..to, copy);
                }
                _ if at < text.len() => text[at] = SIGNS[dice.below(SIGNS.len())],
                _ => {}
            }
        }
        let text = String::from_utf8_lossy(&text);
        match read_verilog(file("top.v", &text), &libraries, &rules, &context) {
            Ok(_) => good += 1,
            Err(wrong) => {
                assert!(!wrong.found.is_empty());
                for found in &wrong.found {
                    let source = &wrong.files[found.span.source.0 as usize];
                    assert!(found.span.end as usize <= source.text.len(), "{found}");
                }
                bad += 1;
            }
        }
    }
    println!("{good} are read, {bad} are refused");
    assert!(bad > good && good > 0, "{good} {bad}");
    assert!(start.elapsed() < Duration::from_secs(120));
}
