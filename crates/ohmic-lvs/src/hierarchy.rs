//! Compares cells that both circuits call many times only once.
//!
//! A pair of cells that match becomes a *box*: one device whose pins are those of the cell. The
//! answer of this module is either a proof that the flat circuits match, or nothing. All else is
//! left to the flat comparison, so a mistake is named where it is in the whole circuit.
//!
//! Boxes alone would not prove that. Flat, devices in parallel and in series are joined, and the
//! border of a cell does not stop that. So a cell is divided first:
//!
//! - A device that could be joined and has all its pins at pins of the cell is *lifted*: each
//!   call has it beside its box. Those at the same pins are joined at once.
//! - A device that could be joined in series at a pin of the cell, and has another pin
//!   inside, keeps the cell open: it is made flat in all circuits that call it.
//! - No device of what is left can ever be joined with one outside. One in parallel would be at
//!   the same net inside, and nets inside belong to one call. Different pins are different nets
//!   outside, as `read` makes another cell of a call that connects two.
//!
//! The boxes therefore hold the same devices as the flat circuit after all joining, and ways to
//! lay the boxes and their contents onto each other make one for the flat circuits.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use crate::circuit::{Circuit, Class, Device, Net, Size};
use crate::compare::{Counted, Pins, classes, note_sizes, pin_name, strictly};
use crate::graph::EXACT;
use crate::kind::Kind;
use crate::read::{Call, Cell, Sheet, read_cells};
use crate::reduce::{in_parallel, joins, reduce};
use crate::report::{RepeatedCell, Report, Verdict};
use crate::rules::{Rules, Traits};
use crate::search::STRICT;
use crate::{Netlist, Side, with_gaps};

/// How many pairs of cells can be looked at in the time for one device.
const PAIRS: usize = 64;

/// A cell that has a partner on the other side.
struct Closed {
    /// The class of its box. Boxes with one class can stand for each other.
    class: usize,
    /// The pins of the cell that are pins of the box.
    pins: Vec<usize>,
    /// The devices beside the box, at pins of the cell.
    lifted: Vec<Device>,
    inside: Tally,
}

/// What boxes hold, in numbers of the flat circuit.
#[derive(Clone, Default)]
struct Tally {
    nets: usize,
    /// By class, once all are joined.
    devices: BTreeMap<usize, usize>,
    /// By name of the cell.
    calls: BTreeMap<String, usize>,
}

impl Tally {
    fn add(&mut self, other: &Self) {
        self.nets += other.nets;
        for (class, count) in &other.devices {
            *self.devices.entry(*class).or_default() += count;
        }
        for (name, count) in &other.calls {
            *self.calls.entry(name.clone()).or_default() += count;
        }
    }
}

/// A circuit with boxes, and what they hold.
#[derive(Default)]
struct View {
    circuit: Circuit,
    inside: Tally,
}

/// A cell that is ready to be compared.
struct Ready {
    circuit: Circuit,
    /// Its net and its label, sorted by label. Equal labels are the same pin.
    pins: Vec<(usize, String)>,
    closed: Closed,
    /// From [`sums`], to tell cells apart without a comparison.
    sizes: BTreeMap<(usize, String), f64>,
}

/// Both circuits with their cells.
struct Design {
    sheets: [Sheet; 2],
    cells: [Vec<Cell>; 2],
    closed: [Vec<Option<Closed>>; 2],
    /// Those of the devices, and behind them those of the boxes.
    classes: Arc<Vec<Class>>,
    /// How many classes are no boxes.
    plain: usize,
    /// How many more devices can be looked at before a flat comparison is as good.
    room: usize,
}

/// Compares two netlists by their cells. Nothing means that this does not tell, and not that
/// they differ.
pub(crate) fn compare(
    netlists: [Netlist<'_>; 2],
    rules: &Rules,
    room: usize,
) -> Option<(Report, Vec<RepeatedCell>)> {
    // Half of it is for reading. More is only needed where calls with other parameters make so many
    // cells that nothing is saved.
    let mut reading = room / 2;
    let (mut layout, mut drawn) = read_cells(netlists[0], Side::Layout, rules, &mut reading)?;
    let (mut schematic, meant) = read_cells(netlists[1], Side::Schematic, rules, &mut reading)?;
    let places = Circuit::align(&mut layout.circuit, &mut schematic.circuit).ok()?;
    drawn.iter_mut().for_each(|cell| cell.sheet.circuit.renumber(&places));
    let classes = std::mem::take(&mut layout.circuit.classes);
    schematic.circuit.classes = Arc::default();
    let cells = [drawn, meant];
    let closed = cells.each_ref().map(|cells| cells.iter().map(|_| None).collect());
    let plain = classes.len();
    let mut design = Design { sheets: [layout, schematic], cells, closed, classes, plain, room };
    for (name, cells) in design.order() {
        design.close(&name, cells)?;
    }
    design.whole().map(|(report, cells)| (with_gaps(report, netlists), cells))
}

impl Design {
    /// The names that cells of both sides have, with the numbers of these cells. Those that
    /// others call come first, and names that call each other are left out.
    fn order(&self) -> Vec<(String, [Vec<usize>; 2])> {
        let mut callers: HashMap<&str, HashSet<&str>> = HashMap::new();
        let mut open: HashMap<&str, usize> = HashMap::new();
        let mut named: HashMap<&str, [Vec<usize>; 2]> = HashMap::new();
        for (side, cells) in self.cells.iter().enumerate() {
            for (at, cell) in cells.iter().enumerate() {
                named.entry(&cell.name).or_default()[side].push(at);
                open.entry(&cell.name).or_default();
                for call in &cell.sheet.calls {
                    let callers = callers.entry(&cells[call.cell].name).or_default();
                    if callers.insert(&cell.name) {
                        *open.entry(&cell.name).or_default() += 1;
                    }
                }
            }
        }
        let is_ready = |name: &&str| open[*name] == 0;
        let mut ready: Vec<&str> = open.keys().copied().filter(is_ready).collect();
        ready.sort_unstable();
        let mut found = Vec::new();
        while let Some(name) = ready.pop() {
            let cells = named.remove(name).unwrap_or_default();
            if cells.iter().all(|numbers| !numbers.is_empty()) {
                found.push((name.to_owned(), cells));
            }
            for caller in callers.get(name).into_iter().flatten() {
                if let Some(count) = open.get_mut(caller) {
                    *count -= 1;
                    if *count == 0 {
                        ready.push(caller);
                    }
                }
            }
        }
        found
    }

    /// Makes boxes of those cells of one name that have a partner. Nothing if this takes too long.
    fn close(&mut self, name: &str, cells: [Vec<usize>; 2]) -> Option<()> {
        let mut ready: [Vec<(usize, Ready)>; 2] = [Vec::new(), Vec::new()];
        for (side, numbers) in cells.into_iter().enumerate() {
            for at in numbers {
                if let Some(found) = self.ready(side, at)? {
                    ready[side].push((at, found));
                }
            }
        }
        let mut partners: Vec<Vec<usize>> = Vec::new();
        for (_, own) in &ready[0] {
            let mut fits = Vec::new();
            self.look_at(ready[1].len().div_ceil(PAIRS))?;
            for (at, (_, other)) in ready[1].iter().enumerate() {
                if self.is_like(own, other) {
                    self.look_at(own.circuit.devices.len() + other.circuit.devices.len())?;
                    if is_same(own, other) {
                        fits.push(at);
                    }
                }
            }
            partners.push(fits);
        }
        // Without their circuits, nothing but `self` has the classes.
        let [mut drawn, mut meant] = ready.map(|side| {
            side.into_iter().map(|(at, ready)| (at, Some(ready.closed))).collect::<Vec<_>>()
        });
        for (own, others) in groups(&partners) {
            let Some(pins) = drawn[own[0]].1.as_ref().map(|closed| closed.pins.len()) else {
                continue;
            };
            let class = self.add_class(name, pins);
            for (side, list, members) in [(0, &mut drawn, own), (1, &mut meant, others)] {
                for member in members {
                    let (at, closed) = &mut list[member];
                    self.closed[side][*at] = closed.take().map(|closed| Closed { class, ..closed });
                }
            }
        }
        Some(())
    }

    /// Whether a comparison is worth it: the same pins, as many devices of each class, and sizes
    /// whose sums are as close as those of cells that match.
    fn is_like(&self, own: &Ready, other: &Ready) -> bool {
        let is_near = |((key, a), (other_key, b)): ((&(usize, String), &f64), (&_, &f64))| {
            // Each size is off by this share of the larger one at most, so the sums are, too.
            let tolerance = self.classes[key.0].traits.tolerance(&key.1).max(EXACT);
            key == other_key && (a - b).abs() <= tolerance * a.max(*b)
        };
        own.pins.iter().map(|pin| &pin.1).eq(other.pins.iter().map(|pin| &pin.1))
            && own.closed.inside.devices == other.closed.inside.devices
            && own.sizes.len() == other.sizes.len()
            && own.sizes.iter().zip(&other.sizes).all(is_near)
    }

    fn look_at(&mut self, devices: usize) -> Option<()> {
        self.room = self.room.checked_sub(devices)?;
        Some(())
    }

    /// Adds the class of a box. Its pins are all different and it is never joined.
    fn add_class(&mut self, name: &str, pins: usize) -> usize {
        Arc::make_mut(&mut self.classes).push(Class {
            name: name.to_owned(),
            pins,
            traits: Traits::new(Kind::Cell),
            ports: None,
            is_unordered: false,
            groups: Vec::new(),
            ignored: BTreeSet::new(),
        });
        self.classes.len() - 1
    }

    /// Divides a cell into what becomes a box and what is beside it. The inner nothing means that
    /// the cell has to stay open.
    fn ready(&mut self, side: usize, at: usize) -> Option<Option<Ready>> {
        let cell = &self.cells[side][at];
        let mut labels: Vec<&str> = cell.pins.iter().map(|pin| &pin.label[..]).collect();
        labels.sort_unstable();
        if labels.windows(2).any(|pair| pair[0] == pair[1]) {
            return Some(None);
        }
        let mut room = self.room;
        let mut view = self.view(side, &cell.sheet, &mut room)?;
        let mut pins = vec![None; view.circuit.nets.len()];
        for (pin, known) in cell.pins.iter().enumerate() {
            pins[known.net] = Some(pin);
            view.circuit.nets[known.net].is_port = true;
        }
        let found = self.divide(cell, view, &pins);
        self.room = room;
        Some(found)
    }

    fn divide(&self, cell: &Cell, mut view: View, pins: &[Option<usize>]) -> Option<Ready> {
        // Only what is never in series can be joined before it is beside the box: a width that
        // adds up would decide there which devices are alike.
        let (mut lifted, mut alike) = (Vec::new(), Vec::new());
        let mut kept = Vec::new();
        for mut device in std::mem::take(&mut view.circuit.devices) {
            let class = &self.classes[device.class];
            let [parallel, series] = joins(&device, class);
            let outside: Option<Vec<usize>> = device.nets.iter().map(|&net| pins[net]).collect();
            if let Some(outside) = outside.filter(|_| parallel || series) {
                device.nets = outside;
                if series {
                    lifted.push(device)
                } else {
                    alike.push(device)
                }
                continue;
            }
            let mut ends = class.traits.kind.pair().into_iter().flatten();
            if series && ends.any(|end| pins[device.nets[end]].is_some()) {
                return None;
            }
            kept.push(device);
        }
        let nets: HashSet<usize> = kept.iter().flat_map(|device| &device.nets).copied().collect();
        let is_used = |pin: &usize| nets.contains(&cell.pins[*pin].net);
        let mut used: Vec<usize> = (0..cell.pins.len()).filter(is_used).collect();
        used.sort_by(|&a, &b| cell.pins[a].label.cmp(&cell.pins[b].label));
        if kept.is_empty() {
            return None;
        }
        lifted.extend(in_parallel(alike, &self.classes));
        view.circuit.devices = kept;
        reduce(&mut view.circuit);
        let mut inside = view.inside;
        *inside.calls.entry(cell.name.clone()).or_default() += 1;
        for device in view.circuit.devices.iter().filter(|device| device.class < self.plain) {
            *inside.devices.entry(device.class).or_default() += 1;
        }
        let nets = view.circuit.devices.iter().flat_map(|device| &device.nets);
        let nets: HashSet<usize> = nets.copied().filter(|&net| pins[net].is_none()).collect();
        inside.nets += nets.len();
        Some(Ready {
            sizes: sums(&view.circuit.devices),
            circuit: view.circuit,
            pins: used
                .iter()
                .map(|&pin| &cell.pins[pin])
                .map(|p| (p.net, p.label.clone()))
                .collect(),
            closed: Closed { class: 0, pins: used, lifted, inside },
        })
    }

    /// A sheet with boxes for the cells that have one, and the others flat. The nets of the sheet
    /// keep their numbers, and no device has a name. Nothing if it has more devices than `room`.
    fn view(&self, side: usize, sheet: &Sheet, room: &mut usize) -> Option<View> {
        let mut view = View::default();
        view.circuit.classes = self.classes.clone();
        view.circuit.nets = vec![nameless(); sheet.circuit.nets.len()];
        let nets: Vec<usize> = (0..sheet.circuit.nets.len()).collect();
        self.add(side, sheet, &nets, &mut view, room)?;
        Some(view)
    }

    /// Adds what is in a sheet. `nets` are the places of its nets in the view.
    fn add(
        &self,
        side: usize,
        sheet: &Sheet,
        nets: &[usize],
        view: &mut View,
        room: &mut usize,
    ) -> Option<()> {
        let at_nets = |device: &Device, nets: &[usize]| Device {
            name: String::new(),
            nets: device.nets.iter().map(|&net| nets[net]).collect(),
            sizes: device.sizes.clone(),
            ..*device
        };
        // The order is that of the flat circuit, on which the rounding of sums depends.
        let mut calls = sheet.calls.iter().peekable();
        for at in 0..=sheet.circuit.devices.len() {
            while let Some(call) = calls.next_if(|call| call.at == at) {
                let outside: Vec<usize> = call.nets.iter().map(|&net| nets[net]).collect();
                let Some(closed) = &self.closed[side][call.cell] else {
                    self.open(side, call, &outside, view, room)?;
                    continue;
                };
                *room = room.checked_sub(1 + closed.lifted.len())?;
                let lifted = closed.lifted.iter().map(|device| at_nets(device, &outside));
                view.circuit.devices.extend(lifted);
                view.circuit.devices.push(Device {
                    name: String::new(),
                    class: closed.class,
                    nets: closed.pins.iter().map(|&pin| outside[pin]).collect(),
                    sizes: Vec::new(),
                    count: 1,
                });
                view.inside.add(&closed.inside);
            }
            if let Some(device) = sheet.circuit.devices.get(at) {
                *room = room.checked_sub(1)?;
                view.circuit.devices.push(at_nets(device, nets));
            }
        }
        Some(())
    }

    /// Adds the inside of a call without a box.
    fn open(
        &self,
        side: usize,
        call: &Call,
        outside: &[usize],
        view: &mut View,
        room: &mut usize,
    ) -> Option<()> {
        let cell = &self.cells[side][call.cell];
        let first = view.circuit.nets.len();
        let mut nets: Vec<usize> = (first..first + cell.sheet.circuit.nets.len()).collect();
        for (pin, &net) in cell.pins.iter().zip(outside) {
            nets[pin.net] = net;
        }
        view.circuit.nets.resize(first + nets.len(), nameless());
        self.add(side, &cell.sheet, &nets, view, room)
    }

    /// Compares the whole circuits. Nothing unless they match.
    fn whole(mut self) -> Option<(Report, Vec<RepeatedCell>)> {
        let mut room = self.room;
        let mut views = Vec::new();
        for (side, sheet) in self.sheets.iter().enumerate() {
            let mut view = self.view(side, sheet, &mut room)?;
            let own = &sheet.circuit;
            if !has_clear_names(own) {
                return None;
            }
            view.circuit.name.clone_from(&own.name);
            view.circuit.nets[..own.nets.len()].clone_from_slice(&own.nets);
            view.circuit.aliases.clone_from(&own.aliases);
            views.push(view);
        }
        let [mut own, mut other] = <[View; 2]>::try_from(views).ok()?;
        reduce(&mut own.circuit);
        reduce(&mut other.circuit);
        let circuits = [&own.circuit, &other.circuit];
        let pins = Pins::new(circuits);
        if pins.lonely.iter().any(|names| !names.is_empty())
            || pins.clashes(circuits).iter().any(|nets| !nets.is_empty())
        {
            return None;
        }
        let (proof, nets) = strictly(circuits, &pins, STRICT);
        proof.ok()?;
        let inside = [&own.inside, &other.inside];
        let counted = self.counted(circuits, inside);
        let warnings =
            self.sheets.each_mut().map(|sheet| std::mem::take(&mut sheet.circuit.warnings));
        let report = Report {
            verdict: Verdict::Match,
            cells: circuits.map(|circuit| circuit.name.clone()),
            nets: [0, 1].map(|side| nets[side] + inside[side].nets),
            named: pins.common.len(),
            classes: classes(&self.classes[..self.plain], &counted),
            sizes: Vec::new(),
            pins: Vec::new(),
            shorts: Vec::new(),
            opens: Vec::new(),
            wrong_pins: Vec::new(),
            lonely: [Vec::new(), Vec::new()],
            warnings,
            not_checked: Vec::new(),
        };
        let calls = inside[0].calls.iter().map(|(name, &count)| RepeatedCell {
            name: name.clone(),
            calls: [count, inside[1].calls.get(name).copied().unwrap_or_default()],
        });
        Some((report, calls.collect()))
    }

    /// The numbers of the flat circuits.
    fn counted(&self, circuits: [&Circuit; 2], inside: [&Tally; 2]) -> Counted {
        let mut sizes = vec![BTreeSet::new(); self.plain];
        for side in [0, 1] {
            note_sizes(&self.sheets[side].circuit, &mut sizes);
            self.cells[side].iter().for_each(|cell| note_sizes(&cell.sheet.circuit, &mut sizes));
        }
        let after = [0, 1].map(|side: usize| {
            let mut counts = circuits[side].counts();
            counts.truncate(self.plain);
            inside[side].devices.iter().for_each(|(&class, count)| counts[class] += count);
            counts
        });
        let [own, other] = [0, 1].map(|side| self.drawn(side));
        Counted { before: [own.0, other.0], after, sizes, left_out: [own.1, other.1] }
    }

    /// How many devices of each class a side has before any are joined, and how many of each
    /// name the rules left out.
    fn drawn(&self, side: usize) -> (Vec<usize>, BTreeMap<String, usize>) {
        let cells = &self.cells[side];
        // How often each cell is there. Callers come behind what they call.
        let mut times = vec![0; cells.len()];
        self.sheets[side].calls.iter().for_each(|call| times[call.cell] += 1);
        for at in (0..cells.len()).rev() {
            for call in &cells[at].sheet.calls {
                times[call.cell] += times[at];
            }
        }
        let mut counts = vec![0; self.plain];
        let mut left_out = BTreeMap::new();
        let whole = std::iter::once((&self.sheets[side], 1));
        for (sheet, times) in whole.chain(cells.iter().map(|cell| &cell.sheet).zip(times)) {
            sheet.circuit.devices.iter().for_each(|device| counts[device.class] += times);
            for (name, count) in &sheet.circuit.left_out {
                *left_out.entry(name.clone()).or_default() += count * times;
            }
        }
        (counts, left_out)
    }
}

const fn nameless() -> Net {
    Net { name: String::new(), is_port: false, is_global: false }
}

/// The sum of each size that is a number, by class and name.
fn sums(devices: &[Device]) -> BTreeMap<(usize, String), f64> {
    let mut sums = BTreeMap::new();
    for device in devices {
        for (name, size) in &device.sizes {
            if let Size::Number(value) = size {
                *sums.entry((device.class, name.clone())).or_default() += value.abs();
            }
        }
    }
    sums
}

/// Whether two cells match with all their pins and sizes.
fn is_same(own: &Ready, other: &Ready) -> bool {
    let pairs = own.pins.iter().zip(&other.pins);
    let common = pairs.map(|((net, label), (partner, _))| (label.clone(), [*net, *partner]));
    let pins = Pins { common: common.collect(), lonely: [Vec::new(), Vec::new()] };
    strictly([&own.circuit, &other.circuit], &pins, STRICT).0.is_ok()
}

/// Divides cells into groups in which each of one side fits each of the other. `partners` has
/// those of the other side that fit each cell. Sizes may differ a little, so a cell can fit two that
/// do not fit the same: these cells have no group.
fn groups(partners: &[Vec<usize>]) -> Vec<(Vec<usize>, Vec<usize>)> {
    let mut found: BTreeMap<&Vec<usize>, Vec<usize>> = BTreeMap::new();
    for (own, others) in partners.iter().enumerate().filter(|(_, others)| !others.is_empty()) {
        found.entry(others).or_default().push(own);
    }
    let mut uses: HashMap<usize, usize> = HashMap::new();
    found.keys().copied().flatten().for_each(|&other| *uses.entry(other).or_default() += 1);
    let is_alone = |others: &[usize]| others.iter().all(|other| uses[other] == 1);
    let found = found.into_iter().filter(|(others, _)| is_alone(others));
    found.map(|(others, own)| (own, others.clone())).collect()
}

/// Whether names cannot be mixed up with each other or with those of nets inside of cells, which
/// have dots. The flat comparison looks for pins among all nets.
fn has_clear_names(circuit: &Circuit) -> bool {
    let mut known = HashSet::new();
    circuit.names().all(|(_, net)| {
        let is_tied = net.is_port || net.is_global;
        // A port that is one net with another one leaves a net without a name.
        net.name.is_empty()
            || known.insert(pin_name(&net.name)) && !(is_tied && net.name.contains('.'))
    })
}
