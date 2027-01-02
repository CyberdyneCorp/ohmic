//! Random circuits with hierarchy: compared by cells, compared flat, and the right answer.
//!
//! The answer comes from a program that knows the circuit before it is a netlist, makes it flat
//! and joins devices in its own way, and colours the corners of the graph. Different colours
//! are a proof that two circuits differ. `OHMIC_LVS_CASES` sets how many circuits to try.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use ohmic_base::SourceId;
use ohmic_circuit::{Changes, LoadContext, Parsed};

use crate::{Netlist, Rules, Verdict, compare_cells, compare_flat, hierarchy};

/// What the netlists do not say. The black box has two pins that can be exchanged.
const RULES: &str = ".device blk kind=cell\n.permute blk 1 2\n.device stack kind=transistor series=yes\n\
                     .equal drawn meant\n";

/// Numbers that look random (the generator `splitmix64`).
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut bits = self.0;
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        bits ^ (bits >> 31)
    }

    fn below(&mut self, count: usize) -> usize {
        (self.next() % count as u64) as usize
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn pick<'a, T>(&mut self, list: &'a [T]) -> &'a T {
        &list[self.below(list.len())]
    }

    fn shuffle<T>(&mut self, list: &mut [T]) {
        for at in (1..list.len()).rev() {
            list.swap(at, self.below(at + 1));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Sort {
    Nmos,
    Pmos,
    Stack,
    Resistor,
    Bipolar,
    Block,
}

/// A number, or this many times the parameter `p` of the cell.
#[derive(Clone, Copy, Debug)]
enum Value {
    Plain(f64),
    Times(f64),
}

impl Value {
    fn at(self, parameter: f64) -> f64 {
        match self {
            Self::Plain(value) => value,
            Self::Times(factor) => factor * parameter,
        }
    }

    fn scaled(self, factor: f64) -> Self {
        match self {
            Self::Plain(value) => Self::Plain(value * factor),
            Self::Times(value) => Self::Times(value * factor),
        }
    }

    fn text(self) -> String {
        match self {
            Self::Plain(value) => value.to_string(),
            Self::Times(factor) => format!("{{{factor}*p}}"),
        }
    }
}

#[derive(Clone, Debug)]
enum Item {
    Device { sort: Sort, nets: Vec<String>, size: Value },
    Call { cell: usize, nets: Vec<String>, given: Option<Value>, copies: usize },
}

impl Item {
    fn nets(&mut self) -> &mut Vec<String> {
        match self {
            Self::Device { nets, .. } | Self::Call { nets, .. } => nets,
        }
    }
}

#[derive(Clone, Debug)]
struct Cell {
    name: String,
    ports: Vec<String>,
    /// The default of its own parameter `p`. Without it `p` is that of the circuit around.
    parameter: Option<f64>,
    items: Vec<Item>,
}

/// Cells call only those before them. The last one is the whole circuit.
type Library = Vec<Cell>;

/// The net that is the same everywhere, unless a cell has a port of this name.
const GLOBAL: &str = "vg";

fn pins(sort: Sort) -> usize {
    match sort {
        Sort::Nmos | Sort::Pmos | Sort::Stack => 4,
        Sort::Resistor => 2,
        Sort::Bipolar => 3,
        Sort::Block => 4,
    }
}

fn device(random: &mut Random, nets: &[String]) -> Item {
    let sort = match random.below(20) {
        0..8 => Sort::Nmos,
        8..14 => Sort::Pmos,
        14 => Sort::Stack,
        15 | 16 => Sort::Resistor,
        17 => Sort::Bipolar,
        _ => Sort::Block,
    };
    let size = [1.0, 2.0, 3.0][random.below(3)];
    let size = if random.chance(30) { Value::Times(size) } else { Value::Plain(size) };
    let nets = (0..pins(sort)).map(|_| random.pick(nets).clone()).collect();
    Item::Device { sort, nets, size }
}

fn library(random: &mut Random) -> Library {
    let mut found: Library = Vec::new();
    let cells = 2 + random.below(3);
    for at in 0..cells {
        let is_top = at + 1 == cells;
        let mut ports: Vec<String> = (0..2 + random.below(4)).map(|at| format!("p{at}")).collect();
        if random.chance(8) {
            ports.push(GLOBAL.to_owned());
        }
        let mut nets = ports.clone();
        nets.extend((0..1 + random.below(5)).map(|at| format!("n{at}")));
        if random.chance(25) {
            nets.push(GLOBAL.to_owned());
        }
        let count = if is_top { random.below(4) } else { 2 + random.below(6) };
        let mut items: Vec<Item> = (0..count).map(|_| device(random, &nets)).collect();
        let calls = if is_top { 2 + random.below(5) } else { random.below(3) };
        for _ in 0..calls.min(calls * at) {
            let cell = random.below(at);
            let given = random.chance(40).then(|| {
                let factor = [1.0, 2.0][random.below(2)];
                if random.chance(40) { Value::Times(factor) } else { Value::Plain(factor) }
            });
            let given = given.filter(|_| found[cell].parameter.is_some());
            let nets = found[cell].ports.iter().map(|_| random.pick(&nets).clone()).collect();
            let copies = if random.chance(10) { 2 } else { 1 };
            items.push(Item::Call { cell, nets, given, copies });
        }
        random.shuffle(&mut items);
        let parameter = (!is_top && random.chance(50)).then_some(2.0);
        let name = match at {
            _ if is_top => "top".to_owned(),
            0 if random.chance(30) => "meant".to_owned(),
            _ => format!("c{at}"),
        };
        found.push(Cell { name, ports, parameter, items });
    }
    found
}

/// Writes the same circuit as a layout would have it.
fn draw(random: &mut Random, library: &mut Library) {
    for at in 0..library.len() {
        if random.chance(20) {
            flatten_call(random, library, at);
        }
        let mut items = Vec::new();
        for item in std::mem::take(&mut library[at].items) {
            divide(random, item, &mut items, at);
        }
        random.shuffle(&mut items);
        let mut names = HashMap::new();
        let ports = library[at].ports.clone();
        for net in items.iter_mut().flat_map(Item::nets) {
            if !ports.contains(net) && net != GLOBAL {
                let next = names.len();
                let name =
                    names.entry(net.clone()).or_insert_with(|| format!("a{}#", 97 * next % 31));
                net.clone_from(name);
            }
        }
        library[at].items = items;
        if at + 1 < library.len() && random.chance(50) {
            exchange_ports(random, library, at);
        }
        if library[at].name == "meant" {
            library[at].name = "drawn".to_owned();
        } else if at + 1 < library.len() && random.chance(5) {
            library[at].name = format!("other{at}");
        }
    }
}

/// Divides a device into fingers or strips, and exchanges pins that can be exchanged.
fn divide(random: &mut Random, item: Item, items: &mut Vec<Item>, at: usize) {
    let Item::Device { sort, mut nets, size } = item else {
        items.push(item);
        return;
    };
    let ends = match sort {
        Sort::Nmos | Sort::Pmos | Sort::Stack => Some((0, 2)),
        Sort::Resistor | Sort::Block => Some((0, 1)),
        Sort::Bipolar => None,
    };
    if let Some((a, b)) = ends.filter(|_| random.chance(50)) {
        nets.swap(a, b);
    }
    let mut add = |nets: Vec<String>, size| items.push(Item::Device { sort, nets, size });
    match sort {
        Sort::Nmos | Sort::Pmos if random.chance(30) => {
            add(nets.clone(), size.scaled(0.5));
            nets.swap(0, 2);
            add(nets, size.scaled(0.5));
        }
        Sort::Resistor if random.chance(30) => {
            let between = format!("strip{at}_{}", random.next());
            add(vec![nets[0].clone(), between.clone()], size.scaled(0.25));
            add(vec![nets[1].clone(), between], size.scaled(0.75));
        }
        _ => add(nets, size),
    }
}

/// Puts the inside of one call in its place, so that the layout has one level less there.
fn flatten_call(random: &mut Random, library: &mut Library, at: usize) {
    let is_call = |item: &Item| matches!(item, Item::Call { copies: 1, .. });
    let places: Vec<usize> =
        (0..library[at].items.len()).filter(|&place| is_call(&library[at].items[place])).collect();
    if places.is_empty() {
        return;
    }
    let place = *random.pick(&places);
    let Item::Call { cell, nets, given, .. } = library[at].items[place].clone() else { return };
    let inner = library[cell].clone();
    // A parameter of the inner cell would need a name of its own here.
    let value = given.or(inner.parameter.map(Value::Plain));
    let resolve = |size: Value| match (size, value) {
        (Value::Times(factor), Some(value)) => value.scaled(factor),
        _ => size,
    };
    let is_free = |cell: usize| library[cell].parameter.is_none();
    let has_free =
        |item: &Item| matches!(item, Item::Call { cell, given: None, .. } if is_free(*cell));
    if value.is_some() && inner.items.iter().any(has_free) {
        return;
    }
    let outside: HashMap<&String, &String> = inner.ports.iter().zip(&nets).collect();
    let prefix = format!("in{place}_");
    let mut items = Vec::new();
    for mut item in inner.items.clone() {
        for net in item.nets() {
            *net = match outside.get(net) {
                Some(outer) => (*outer).clone(),
                None if net == GLOBAL => net.clone(),
                None => format!("{prefix}{net}"),
            };
        }
        match &mut item {
            Item::Device { size, .. } => *size = resolve(*size),
            Item::Call { given, .. } => *given = given.map(resolve),
        }
        items.push(item);
    }
    // A port here could hide the net of the whole circuit.
    let is_hidden = library[at].ports.iter().any(|port| port == GLOBAL);
    if !is_hidden {
        library[at].items.splice(place..=place, items);
    }
}

/// Gives the ports of a cell another order, in its definition and in all calls.
fn exchange_ports(random: &mut Random, library: &mut Library, at: usize) {
    let mut order: Vec<usize> = (0..library[at].ports.len()).collect();
    random.shuffle(&mut order);
    let turned = |names: &[String]| order.iter().map(|&at| names[at].clone()).collect();
    library[at].ports = turned(&library[at].ports);
    for cell in library.iter_mut() {
        for item in &mut cell.items {
            if let Item::Call { cell, nets, .. } = item
                && *cell == at
            {
                *nets = turned(nets);
            }
        }
    }
}

/// Changes one thing in a cell. It can have no effect, as where both nets are one outside.
fn spoil(random: &mut Random, library: &mut Library) {
    let places: Vec<usize> =
        (0..library.len()).filter(|&at| !library[at].items.is_empty()).collect();
    let at = *random.pick(&places);
    let nets: Vec<String> = library[at].items.iter_mut().flat_map(|i| i.nets().clone()).collect();
    let extra = device(random, &nets);
    let other = random.pick(&nets).clone();
    let items = &mut library[at].items;
    let place = random.below(items.len());
    match random.below(8) {
        0 => drop(items.remove(place)),
        1 => items.push(extra),
        2 => {
            let same = items[place].clone();
            items.push(same);
        }
        3 | 4 => {
            let nets = items[place].nets();
            let pin = random.below(nets.len());
            nets[pin] = other;
        }
        5 => {
            let nets = items[place].nets();
            let (a, b) = (random.below(nets.len()), random.below(nets.len()));
            nets.swap(a, b);
        }
        6 => match &mut items[place] {
            Item::Device { size, .. } => *size = size.scaled(*random.pick(&[0.5, 1.2, 2.0])),
            Item::Call { given: Some(given), .. } => *given = given.scaled(2.0),
            Item::Call { copies, .. } => *copies += 1,
        },
        _ => {
            let count = library[at].ports.len();
            let (a, b) = (random.below(count), random.below(count));
            library[at].ports.swap(a, b);
        }
    }
}

/// Changes sizes by less than the tolerance, in some places.
fn shake(random: &mut Random, library: &mut Library) {
    for item in library.iter_mut().flat_map(|cell| &mut cell.items) {
        if let Item::Device { size, .. } = item
            && random.chance(30)
        {
            *size = size.scaled(*random.pick(&[0.9935, 1.0065, 1.0099]));
        }
    }
}

fn write(library: &Library) -> String {
    let mut out = format!("* circuit\n.global {GLOBAL}\n.param p=3\n");
    for cell in library {
        let own = cell.parameter.map_or_else(String::new, |value| format!(" p={value}"));
        let _ = writeln!(out, ".subckt {} {}{own}", cell.name, cell.ports.join(" "));
        for (at, item) in cell.items.iter().enumerate() {
            let _ = match item {
                Item::Device { sort, nets, size } => {
                    let (nets, size) = (nets.join(" "), size.text());
                    match sort {
                        Sort::Nmos => writeln!(out, "M{at} {nets} nch w={size} l=1"),
                        Sort::Pmos => writeln!(out, "M{at} {nets} pch w={size} l=1"),
                        Sort::Stack => writeln!(out, "X{at} {nets} stack w=1 l={size}"),
                        Sort::Resistor => writeln!(out, "R{at} {nets} {size}"),
                        Sort::Bipolar => writeln!(out, "Q{at} {nets} npn"),
                        Sort::Block => writeln!(out, "X{at} {nets} blk size={size}"),
                    }
                }
                Item::Call { cell, nets, given, copies } => {
                    let given = given.map_or_else(String::new, |p| format!(" p={}", p.text()));
                    let copies = if *copies > 1 { format!(" m={copies}") } else { String::new() };
                    let name = &library[*cell].name;
                    writeln!(out, "X{at} {} {name}{given}{copies}", nets.join(" "))
                }
            };
        }
        out.push_str(".ends\n");
    }
    out
}

/// A flat device: what it is, its nets and its size.
type Flat = (Sort, Vec<String>, f64);

fn flat(
    library: &Library,
    cell: usize,
    path: &str,
    p: f64,
    outside: &[String],
    out: &mut Vec<Flat>,
) {
    let inner = &library[cell];
    let place = |net: &String| match inner.ports.iter().position(|port| port == net) {
        Some(at) => outside[at].clone(),
        None if net == GLOBAL => GLOBAL.to_owned(),
        None => format!("{path}{net}"),
    };
    for (at, item) in inner.items.iter().enumerate() {
        match item {
            Item::Device { sort, nets, size } => {
                let size = if *sort == Sort::Bipolar { 1.0 } else { size.at(p) };
                out.push((*sort, nets.iter().map(place).collect(), size));
            }
            Item::Call { cell, nets, given, copies } => {
                let nets: Vec<String> = nets.iter().map(place).collect();
                let value = given.map(|value| value.at(p)).or(library[*cell].parameter);
                for copy in 0..*copies {
                    let path = format!("{path}x{at}_{copy}.");
                    flat(library, *cell, &path, value.unwrap_or(p), &nets, out);
                }
            }
        }
    }
}

fn whole(library: &Library) -> Vec<Flat> {
    let mut found = Vec::new();
    let top = library.len() - 1;
    flat(library, top, "", 3.0, &library[top].ports, &mut found);
    for (sort, nets, _) in &mut found {
        match sort {
            Sort::Nmos | Sort::Pmos | Sort::Stack if nets[2] < nets[0] => nets.swap(0, 2),
            Sort::Resistor | Sort::Block if nets[1] < nets[0] => nets.swap(0, 1),
            _ => {}
        }
    }
    found
}

/// Whether resistors make a ring. What is joined first in it decides its value, in parallel or in
/// series, so drawing one of them as strips can change the circuit.
fn has_ring(library: &Library) -> bool {
    let ports = &library[library.len() - 1].ports;
    let mut devices = whole(library);
    while let Some((a, b, one)) = pair(&devices, ports) {
        if one.0 == Sort::Resistor && devices[a].1 == devices[b].1 {
            return true;
        }
        devices.remove(b);
        devices[a] = one;
    }
    devices.iter().any(|one| one.0 == Sort::Resistor && one.1[0] == one.1[1])
}

/// Joins two devices at a time until there are none to join.
fn joined(mut devices: Vec<Flat>, ports: &[String]) -> Vec<Flat> {
    while let Some((a, b, one)) = pair(&devices, ports) {
        devices.remove(b);
        devices[a] = one;
    }
    devices
}

fn pair(devices: &[Flat], ports: &[String]) -> Option<(usize, usize, Flat)> {
    let pairs = (0..devices.len()).flat_map(|a| (a + 1..devices.len()).map(move |b| (a, b)));
    for (a, b) in pairs.clone() {
        let ((sort, nets, size), (other, others, added)) = (&devices[a], &devices[b]);
        if sort != other || nets != others {
            continue;
        }
        let size = match sort {
            Sort::Nmos | Sort::Pmos => size + added,
            Sort::Resistor => size * added / (size + added),
            // Only its width adds up, and the lengths have to agree.
            Sort::Stack | Sort::Bipolar | Sort::Block => continue,
        };
        return Some((a, b, (*sort, nets.clone(), size)));
    }
    let pins = |net: &String| devices.iter().flat_map(|one| &one.1).filter(|n| *n == net).count();
    for (a, b) in pairs {
        let ((sort, nets, size), (other, others, added)) = (&devices[a], &devices[b]);
        if sort != other || *sort != Sort::Resistor || nets == others {
            continue;
        }
        let is_inner = |net: &String| !ports.contains(net) && net != GLOBAL && pins(net) == 2;
        if let Some(net) = nets.iter().find(|net| others.contains(net) && is_inner(net)) {
            let ends = nets.iter().chain(others).filter(|other| *other != net);
            let mut ends: Vec<String> = ends.cloned().collect();
            ends.sort();
            return Some((a, b, (*sort, ends, size + added)));
        }
    }
    None
}

/// Colours that only depend on the circuit and not on its names. Different lists are a proof that
/// the circuits differ.
fn colours(library: &Library) -> Vec<(String, usize)> {
    let ports = &library[library.len() - 1].ports;
    let devices = joined(whole(library), ports);
    let mut nets: BTreeMap<&String, u64> = BTreeMap::new();
    let hash = |text: String| {
        let step = |sum: u64, byte: u8| (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        text.bytes().fold(0xcbf2_9ce4_8422_2325, step)
    };
    for net in devices.iter().flat_map(|device| &device.1) {
        let is_named = ports.contains(net) || net == GLOBAL;
        nets.insert(net, if is_named { hash(net.clone()) } else { 1 });
    }
    let label = |sort: Sort, pin: usize| match (sort, pin) {
        (Sort::Nmos | Sort::Pmos | Sort::Stack, 2) | (Sort::Resistor | Sort::Block, 1) => 0,
        _ => pin,
    };
    for _ in 0..12 {
        let mut next: BTreeMap<&String, Vec<String>> = BTreeMap::new();
        for (sort, own, size) in &devices {
            let mut around: Vec<String> = own
                .iter()
                .enumerate()
                .map(|(p, net)| format!("{}:{}", label(*sort, p), nets[net]))
                .collect();
            around.sort();
            let colour = hash(format!("{sort:?} {size:.5} {around:?}"));
            for (pin, net) in own.iter().enumerate() {
                next.entry(net).or_default().push(format!("{} {colour}", label(*sort, pin)));
            }
        }
        for (net, mut around) in next {
            around.sort();
            let old = nets[net];
            nets.insert(net, hash(format!("{old} {around:?}")));
        }
    }
    let mut counts = BTreeMap::new();
    for colour in nets.values() {
        *counts.entry(colour.to_string()).or_insert(0) += 1;
    }
    for (sort, _, size) in &devices {
        *counts.entry(format!("{sort:?} {size:.5}")).or_insert(0) += 1;
    }
    counts.into_iter().collect()
}

fn parsed(text: &str) -> Parsed {
    Parsed::read("a.spice".into(), text.to_owned(), &Changes::default(), &LoadContext::default())
}

/// What became of the circuits.
#[derive(Debug, Default)]
struct Seen {
    cases: usize,
    matches: usize,
    /// Matches that the cells alone have proven.
    by_cells: usize,
    /// Mistakes that change the circuit, and those that do not.
    wrong: usize,
    harmless: usize,
    undecided: usize,
    /// Circuits whose right answer is not known here. Both comparisons must still agree.
    open: usize,
}

#[test]
fn cells_and_flat_circuits_have_one_report() {
    let cases = std::env::var("OHMIC_LVS_CASES").ok().and_then(|text| text.parse().ok());
    let first = std::env::var("OHMIC_LVS_FIRST").ok().and_then(|text| text.parse().ok());
    let (cases, first) = (cases.unwrap_or(400), first.unwrap_or(0));
    let mut rules = Rules::default();
    assert_eq!(rules.read(SourceId(0), RULES), []);
    let mut seen = Seen::default();
    for case in first..first + cases {
        check(case, &rules, &mut seen);
    }
    // Seen with `--nocapture`, for runs with more circuits.
    eprintln!("{seen:?}");
    assert_eq!(seen.undecided, 0);
    // Without this the test could pass and show nothing.
    assert!(3 * seen.by_cells > seen.matches && 5 * seen.wrong > seen.cases, "{seen:?}");
}

fn check(case: u64, rules: &Rules, seen: &mut Seen) {
    let mut random = Random(case);
    let schematic = library(&mut random);
    if colours(&schematic).is_empty() {
        return;
    }
    let mut layout = schematic.clone();
    draw(&mut random, &mut layout);
    let is_spoiled = case % 2 == 1;
    if is_spoiled {
        spoil(&mut random, &mut layout);
    }
    let is_shaken = random.chance(10);
    if is_shaken {
        shake(&mut random, &mut layout);
    }
    let texts = [write(&layout), write(&schematic)];
    let netlists = [parsed(&texts[0]), parsed(&texts[1])];
    let netlists = [0, 1].map(|side: usize| Netlist { parsed: &netlists[side], cell: Some("top") });
    let show = || format!("case {case}\n{}\n{}", texts[0], texts[1]);
    let Ok(flat) = compare_flat(netlists, rules) else {
        // A mistake can leave a side without any device, or a port connected twice.
        assert!(hierarchy::compare(netlists, rules, usize::MAX).is_none(), "{}", show());
        return;
    };
    seen.cases += 1;
    let (usual, _) = compare_cells(netlists, rules).unwrap();
    assert_eq!(usual, flat, "{}", show());
    if let Some((report, cells)) = hierarchy::compare(netlists, rules, usize::MAX) {
        assert_eq!(report, flat, "{}", show());
        seen.by_cells += usize::from(!cells.is_empty());
    }
    let is_match = flat.verdict == Verdict::Match;
    seen.matches += usize::from(is_match);
    seen.undecided += usize::from(flat.verdict == Verdict::Undecided);
    let is_same = colours(&layout) == colours(&schematic);
    if is_shaken || has_ring(&schematic) || is_same && has_ring(&layout) {
        seen.open += 1;
    } else if is_same {
        seen.harmless += usize::from(is_spoiled);
        assert!(is_match, "{}", show());
    } else {
        seen.wrong += 1;
        assert!(is_spoiled && !is_match, "{}", show());
    }
}
