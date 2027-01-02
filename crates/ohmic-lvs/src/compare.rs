//! The steps of a comparison, from the strict question to the search for a reason.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::circuit::{Circuit, Class, Net};
use crate::diagnose::diagnose;
use crate::graph::{Graph, size_groups, unlike_sizes};
use crate::partition::Partition;
use crate::reduce::reduce;
use crate::report::{
    ClassReport, DeviceName, PinDifference, Report, SizeDifference, Verdict, WrongNet,
};
use crate::search::{Care, Failure, USUAL, is_proof, search};

/// The nets of both circuits that a name ties together.
pub(crate) struct Pins {
    /// Pins of both circuits, with their nets.
    pub(crate) common: BTreeMap<String, [usize; 2]>,
    /// Pins that only one circuit has.
    pub(crate) lonely: [Vec<String>; 2],
}

impl Pins {
    pub(crate) fn new(circuits: [&Circuit; 2]) -> Self {
        let names = circuits.map(|circuit| {
            // A net inside can have the name of a pin, which then counts.
            let named = |is_wanted: bool| {
                let named = circuit.names().filter(move |(_, net)| is_tied(net) == is_wanted);
                named.map(move |(at, net)| (pin_name(&net.name), (at, is_wanted)))
            };
            named(false).chain(named(true)).collect::<HashMap<_, _>>()
        });
        let mut pins = Self { common: BTreeMap::new(), lonely: [Vec::new(), Vec::new()] };
        for side in [0, 1] {
            let other = 1 - side;
            for (at, net) in circuits[side].names() {
                if !is_tied(net) {
                    continue;
                }
                // The main circuit of a netlist has no pins; its nets of these names stand for them.
                let is_main = circuits[other].name.is_none();
                let found = names[other].get(&pin_name(&net.name)).copied();
                match found.filter(|(_, is_tied)| is_main || *is_tied) {
                    Some((found, _)) => {
                        let nets = if side == 0 { [at, found] } else { [found, at] };
                        pins.common.insert(pin_name(&net.name), nets);
                    }
                    None if net.is_port => pins.lonely[side].push(net.name.clone()),
                    None => {}
                }
            }
        }
        pins
    }

    /// Pins that are one net on one side and several on the other: shorts of the layout, and opens.
    /// Without a device at them, nothing else would tell.
    pub(crate) fn clashes(&self, circuits: [&Circuit; 2]) -> [Vec<WrongNet>; 2] {
        [0, 1].map(|side: usize| {
            let mut parts: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
            for nets in self.common.values() {
                parts.entry(nets[side]).or_default().insert(nets[1 - side]);
            }
            let name = |side: usize, net: usize| circuits[side].nets[net].name.clone();
            let several = parts.into_iter().filter(|(_, parts)| parts.len() > 1);
            let wrong = several.map(|(net, parts)| WrongNet {
                net: name(side, net),
                parts: parts.into_iter().map(|part| name(1 - side, part)).collect(),
            });
            wrong.collect()
        })
    }

    /// The pin of each net of one side, as a number that is the same on both.
    fn numbers(&self, side: usize) -> HashMap<usize, u32> {
        self.common.values().enumerate().map(|(at, nets)| (nets[side], at as u32)).collect()
    }
}

fn is_tied(net: &Net) -> bool {
    net.is_port || net.is_global
}

/// Programs write the wires of a bus as `d[3]` or `d<3>`.
pub(crate) fn pin_name(name: &str) -> String {
    name.replace('<', "[").replace('>', "]")
}

/// What a corner must have in common with its partner from the start.
type Key = (u32, Vec<u32>);

/// Compares two circuits whose classes are aligned.
pub(crate) fn compare(mut circuits: [Circuit; 2]) -> Report {
    let before = [circuits[0].counts(), circuits[1].counts()];
    circuits.iter_mut().for_each(reduce);
    let circuits = [&circuits[0], &circuits[1]];
    let pins = Pins::new(circuits);
    let mut report = Report {
        verdict: Verdict::Mismatch,
        cells: circuits.map(|circuit| circuit.name.clone()),
        nets: [0, 0],
        named: pins.common.len(),
        classes: classes(&circuits[0].classes, &Counted::new(circuits, before)),
        sizes: Vec::new(),
        pins: pins
            .lonely
            .iter()
            .enumerate()
            .flat_map(|(side, names)| {
                names.iter().map(move |name| {
                    let mut nets = [None, None];
                    nets[side] = Some(name.clone());
                    PinDifference { pin: name.clone(), nets }
                })
            })
            .collect(),
        shorts: Vec::new(),
        opens: Vec::new(),
        wrong_pins: Vec::new(),
        lonely: [Vec::new(), Vec::new()],
        warnings: circuits.map(|circuit| circuit.warnings.clone()),
        not_checked: Vec::new(),
    };
    let clashes = pins.clashes(circuits);
    let is_clear = clashes.iter().all(Vec::is_empty);
    let strict = strictly(circuits, &pins, USUAL);
    report.nets = strict.1;
    if strict.0.is_ok() && report.pins.is_empty() && is_clear {
        report.verdict = Verdict::Match;
        return report;
    }
    match loosely(circuits, &pins) {
        Ok(partners) => {
            differences(circuits, &pins, &partners, &mut report);
            if report.pins.is_empty() && report.sizes.is_empty() && is_clear {
                // The strict search gave up, and this one has found a way without a difference.
                report.verdict = Verdict::Match;
            }
        }
        Err(failure) => {
            diagnose(circuits, &pins, &mut report);
            if [strict.0.err(), Some(failure)] == [Some(Failure::Undecided); 2] {
                report.verdict = Verdict::Undecided;
            }
        }
    }
    for (list, found) in [&mut report.shorts, &mut report.opens].into_iter().zip(clashes) {
        let new = found.into_iter().filter(|new| list.iter().all(|old| old.net != new.net));
        let new: Vec<_> = new.collect();
        list.extend(new);
    }
    report
}

/// What a report says about the devices of each class. Pairs are for layout and schematic.
pub(crate) struct Counted {
    pub(crate) before: [Vec<usize>; 2],
    pub(crate) after: [Vec<usize>; 2],
    /// The sizes of each class.
    pub(crate) sizes: Vec<BTreeSet<String>>,
    pub(crate) left_out: [BTreeMap<String, usize>; 2],
}

impl Counted {
    fn new(circuits: [&Circuit; 2], before: [Vec<usize>; 2]) -> Self {
        let mut sizes = vec![BTreeSet::new(); circuits[0].classes.len()];
        circuits.iter().for_each(|circuit| note_sizes(circuit, &mut sizes));
        let after = circuits.map(Circuit::counts);
        let left_out = circuits.map(|circuit| circuit.left_out.clone());
        Self { before, after, sizes, left_out }
    }
}

/// Adds the names of the sizes that the devices of each class have.
pub(crate) fn note_sizes(circuit: &Circuit, sizes: &mut [BTreeSet<String>]) {
    for device in &circuit.devices {
        let known = &mut sizes[device.class];
        for (name, _) in &device.sizes {
            if !known.contains(name) {
                known.insert(name.clone());
            }
        }
    }
}

pub(crate) fn classes(classes: &[Class], counted: &Counted) -> Vec<ClassReport> {
    let Counted { before, after, sizes, left_out } = counted;
    let mut found: Vec<ClassReport> = classes
        .iter()
        .zip(sizes)
        .enumerate()
        .map(|(at, (class, sizes))| ClassReport {
            name: class.name.clone(),
            kind: class.traits.kind,
            drawn: [before[0][at], before[1][at]],
            devices: [after[0][at], after[1][at]],
            left_out: [0, 0],
            sizes: sizes.iter().cloned().collect(),
            ignored: class.ignored.iter().cloned().collect(),
            is_only_pins: class.traits.kind == crate::Kind::Cell && class.ports.is_some(),
        })
        .collect();
    for (side, names) in left_out.iter().enumerate() {
        for (name, count) in names {
            let is_same = |class: &ClassReport| class.name == *name && class.devices == [0, 0];
            let at = found.iter().position(is_same).unwrap_or_else(|| {
                found.push(ClassReport::left_out(name.clone()));
                found.len() - 1
            });
            found[at].left_out[side] = *count;
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

/// Whether the circuits are the same with their pins and sizes. Also counts their nets.
pub(crate) fn strictly(
    circuits: [&Circuit; 2],
    pins: &Pins,
    care: Care,
) -> (Result<Vec<usize>, Failure>, [usize; 2]) {
    let numbers = [0, 1].map(|side| pins.numbers(side));
    let graphs = [0, 1]
        .map(|side: usize| Graph::new(circuits[side], |net| numbers[side].contains_key(&net)));
    let counts = [graphs[0].nets.len(), graphs[1].nets.len()];
    let groups = size_groups(circuits);
    let keys = [0, 1].map(|side: usize| {
        let graph = &graphs[side];
        let devices = groups[side].iter().zip(&graph.circuit.devices);
        let devices = devices.map(|(sizes, device)| -> Key {
            (0, std::iter::once(device.class as u32).chain(sizes.iter().copied()).collect())
        });
        let nets = graph
            .nets
            .iter()
            .map(|net| -> Key { (1, numbers[side].get(net).copied().into_iter().collect()) });
        devices.chain(nets).collect::<Vec<_>>()
    });
    let graphs = [&graphs[0], &graphs[1]];
    let agree =
        |own: usize, other: usize| unlike_sizes(circuits, [own, other], care.margin).is_empty();
    let found = Partition::new(graphs, &keys, &agree)
        .map_err(|_| Failure::Different)
        .and_then(|mut partition| search(&mut partition, &|_, _| None, care.patience))
        .and_then(|partners| {
            let is_right = is_proof(graphs, &partners)
                && (0..graphs[0].devices).all(|at| agree(at, partners[at]))
                && pins.common.values().all(|nets| {
                    let [own, other] = [0, 1].map(|side: usize| graphs[side].corners[nets[side]]);
                    own.map(|own| partners[own]) == other
                });
            if is_right { Ok(partners) } else { Err(Failure::Undecided) }
        });
    (found, counts)
}

/// The partner of each net and device if only connections count, with as many pins and sizes
/// in their places as possible.
struct Partners {
    devices: Vec<usize>,
    /// By net of the layout.
    nets: HashMap<usize, usize>,
}

fn loosely(circuits: [&Circuit; 2], pins: &Pins) -> Result<Partners, Failure> {
    let graphs = circuits.map(|circuit| Graph::new(circuit, |_| false));
    let keys = graphs.each_ref().map(|graph| {
        let devices = graph.circuit.devices.iter().map(|device| (0, device.class));
        devices.chain(graph.nets.iter().map(|_| (1, 0))).collect::<Vec<_>>()
    });
    let graphs = [&graphs[0], &graphs[1]];
    let agree = |_: usize, _: usize| true;
    let mut partition = Partition::new(graphs, &keys, &agree).map_err(|_| Failure::Different)?;
    partition.refine().map_err(|_| Failure::Different)?;
    for nets in pins.common.values() {
        let [own, other] = [0, 1].map(|side: usize| graphs[side].corners[nets[side]]);
        let (Some(own), Some(other)) = (own, other) else { continue };
        let mark = partition.mark();
        if partition.pair([own, other]).and_then(|()| partition.refine()).is_err() {
            partition.undo(mark);
        }
    }
    // Nets that look alike differ in the sizes of their devices.
    let fits = |own: usize, other: usize| {
        if own < graphs[0].devices {
            return unlike_sizes(circuits, [own, other], 0.0).is_empty();
        }
        let mut left = graphs[1].edges(other).to_vec();
        graphs[0].edges(own).iter().all(|&(device, pin)| {
            let partner = left.iter().position(|&(partner, other_pin)| {
                let devices = [device as usize, partner as usize];
                pin == other_pin && unlike_sizes(circuits, devices, 0.0).is_empty()
            });
            partner.map(|at| left.swap_remove(at)).is_some()
        })
    };
    let best =
        |own: usize, others: &[usize]| others.iter().copied().find(|&other| fits(own, other));
    let partners = search(&mut partition, &best, USUAL.patience)?;
    if !is_proof(graphs, &partners) {
        return Err(Failure::Undecided);
    }
    let nets = graphs[0].nets.iter().enumerate();
    let nets =
        nets.filter_map(|(at, &net)| Some((net, graphs[1].net(partners[graphs[0].devices + at])?)));
    let nets = nets.collect();
    Ok(Partners { devices: partners[..graphs[0].devices].to_vec(), nets })
}

/// Notes the sizes and pins that differ between circuits with the same connections.
fn differences(circuits: [&Circuit; 2], pins: &Pins, partners: &Partners, report: &mut Report) {
    for (own, &other) in partners.devices.iter().enumerate() {
        for (size, values) in unlike_sizes(circuits, [own, other], 0.0) {
            let devices = [(0, own), (1, other)]
                .map(|(side, at): (usize, usize)| DeviceName::new(circuits[side], at));
            report.sizes.push(SizeDifference { devices, size, values });
        }
    }
    for (pin, nets) in &pins.common {
        let expected = partners.nets.get(&nets[0]).copied();
        let is_used = partners.nets.values().any(|&net| net == nets[1]);
        if expected == Some(nets[1]) || expected.is_none() && !is_used {
            continue;
        }
        let name = |net: usize| circuits[1].nets[net].name.clone();
        let own = expected.map(name);
        let other = is_used.then(|| name(nets[1]));
        report.pins.push(PinDifference { pin: pin.clone(), nets: [own, other] });
    }
}
