//! Reads each subcircuit once for all calls that give it the same.
//!
//! What is inside depends on more than the definition: on the parameters that a call gives, on
//! those of the circuits around it that are used inside, and on pins that are one net outside.
//! Two calls share a [`Cell`] only if all of these are the same.

use std::collections::HashMap;
use std::sync::Arc;

use ohmic_base::{Diagnostic, SourceId};
use ohmic_syntax::Subcircuit;

use super::{Called, Frame, MAX_DEPTH, MAX_DEVICES, Problem, Reader, fail, read_with};
use crate::circuit::{Circuit, Size};
use crate::code;
use crate::compare::pin_name;
use crate::rules::{Rules, start_of};
use crate::{Netlist, Side};

/// More calls of one cell that look the same and find other parameters around them than this, and
/// nothing is gained.
const MAX_VARIANTS: usize = 64;

/// Devices and calls of cells.
#[derive(Default)]
pub(crate) struct Sheet {
    /// The devices that are not in a cell. Only the whole circuit has classes and warnings.
    pub(crate) circuit: Circuit,
    pub(crate) calls: Vec<Call>,
    /// How many devices there are with those inside the calls.
    devices: usize,
}

/// One call of a cell.
pub(crate) struct Call {
    /// The number of the cell. Cells come after all those that they call.
    pub(crate) cell: usize,
    /// The net at each of its pins.
    pub(crate) nets: Vec<usize>,
    /// How many devices of the sheet are before it.
    pub(crate) at: usize,
}

/// A net of a cell that is known outside: a port, or several that are one net there, or a net of
/// `.global`.
pub(crate) struct Pin {
    pub(crate) net: usize,
    /// What it is called, the same on both sides.
    pub(crate) label: String,
    source: Source,
}

enum Source {
    /// The number of the port.
    Port(usize),
    Global(String),
}

/// A subcircuit with one set of parameters.
pub(crate) struct Cell {
    /// What the schematic calls it.
    pub(crate) name: String,
    pub(crate) sheet: Sheet,
    pub(crate) pins: Vec<Pin>,
    /// How deeply instances nest inside.
    height: usize,
    /// The parameters around the call that it has used, or looked for in vain.
    free: HashMap<String, Option<Size>>,
}

/// What a port of a call is connected to.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Tie {
    /// The first port with the same net, which can be this one.
    Port(usize),
    Global(String),
}

/// A size bit by bit, as zero and negative zero can lead to different devices.
#[derive(PartialEq, Eq, Hash)]
enum Exact {
    Number(u64),
    Text(String),
}

impl Exact {
    fn new(size: &Size) -> Self {
        match size {
            Size::Number(value) => Self::Number(value.to_bits()),
            Size::Text(text) => Self::Text(text.clone()),
        }
    }
}

/// What calls that share a cell have in common: the definition, and what they give it.
type Key = (*const Subcircuit, Vec<Tie>, Vec<(String, Exact)>);

/// A cell that is being read.
struct Border {
    /// Its instance. All before it are outside.
    frame: usize,
    free: HashMap<String, Option<Size>>,
}

/// The cells that are known so far.
#[derive(Default)]
pub(crate) struct Cells {
    /// How many more devices and calls may be read before this is not worth it.
    room: usize,
    found: Vec<Cell>,
    known: HashMap<Key, Vec<usize>>,
    borders: Vec<Border>,
    /// The calls of the cell that is being read.
    calls: Vec<Call>,
    /// How many devices there are inside of these calls.
    inside: usize,
    /// The deepest instance so far.
    deepest: usize,
}

impl Cells {
    pub(super) const fn has_devices(&self) -> bool {
        self.inside > 0
    }

    /// Notes how deeply instances nest.
    pub(super) fn reach(&mut self, depth: usize) {
        self.deepest = self.deepest.max(depth);
    }

    /// Notes that an instance has looked for a parameter, and found it in the instance `place`.
    pub(super) fn note(
        &mut self,
        name: &str,
        frame: usize,
        place: Option<usize>,
        size: Option<&Size>,
    ) {
        for border in &mut self.borders {
            let is_outside = place.is_none_or(|place| place < border.frame);
            if frame >= border.frame && is_outside && !border.free.contains_key(name) {
                border.free.insert(name.to_owned(), size.cloned());
            }
        }
    }
}

/// Reads one side with its cells. Nothing if there is any error, which [`super::read`] tells, or if
/// more than `room` devices and calls have to be read, of which it takes what it needs.
pub(crate) fn read_cells(
    netlist: Netlist<'_>,
    side: Side,
    rules: &Rules,
    room: &mut usize,
) -> Option<(Sheet, Vec<Cell>)> {
    let cells = Cells { room: *room, ..Cells::default() };
    let (circuit, cells) = read_with(netlist, side, rules, Some(cells)).ok()?;
    let Cells { room: left, found, calls, inside, .. } = cells?;
    *room = left;
    let devices = circuit.devices.len() + inside;
    Some((Sheet { circuit, calls, devices }, found))
}

impl Reader<'_> {
    /// Forgets all cells once the main circuit gets other definitions.
    pub(super) fn forget_cells(&mut self, frame: usize) {
        if let Some(cells) = self.cells.as_mut().filter(|_| frame == 0) {
            cells.known.clear();
        }
    }

    /// Notes the calls of a cell, and reads it unless an equal call did so before.
    pub(super) fn call_once(&mut self, mut call: Called<'_>) -> Problem {
        for (_, usual) in &call.cell.optional {
            let net = self.net(call.frame, &usual.text);
            call.nets.push(net);
        }
        let ties = self.ties(&call.nets);
        let given = call.given.iter().map(|(name, size)| (name.clone(), Exact::new(size)));
        let key = (Arc::as_ptr(&call.cell), ties.clone(), given.collect());
        let found = match self.known_cell(&key, call.frame)? {
            Some(found) => found,
            None => self.read_cell(&call, &ties, key)?,
        };
        self.add_calls(&call, found)
    }

    fn add_calls(&mut self, call: &Called<'_>, number: usize) -> Problem {
        let Some(cells) = &self.cells else { return Ok(()) };
        let found = &cells.found[number];
        let (height, inside) = (found.height, found.sheet.devices);
        // The pins of `.global` are nets of the whole circuit, which exist from now on.
        let places: Vec<Result<usize, String>> = found
            .pins
            .iter()
            .map(|pin| match &pin.source {
                Source::Port(port) => Ok(call.nets[*port]),
                Source::Global(name) => Err(name.clone()),
            })
            .collect();
        let nets: Vec<usize> = places
            .into_iter()
            .map(|place| place.unwrap_or_else(|name| self.global(&name)))
            .collect();
        let at = self.circuit.devices.len();
        let Some(cells) = &mut self.cells else { return Ok(()) };
        cells.reach(call.depth + height);
        let total = call.copies.saturating_mul(inside).saturating_add(cells.inside + at);
        if call.depth + height >= MAX_DEPTH || total > MAX_DEVICES {
            return fail(code::TOO_LARGE, "the circuit is too large", call.element.span);
        }
        cells.inside += call.copies * inside;
        let calls = (0..call.copies).map(|_| Call { cell: number, nets: nets.clone(), at });
        cells.calls.extend(calls);
        Ok(())
    }

    /// Which ports are one net, and which are at a net of `.global`.
    fn ties(&self, nets: &[usize]) -> Vec<Tie> {
        let mut first = HashMap::new();
        let tie = |(port, &net): (usize, &usize)| {
            let Some(known) = self.circuit.nets.get(net).filter(|net| net.is_global) else {
                return Tie::Port(*first.entry(net).or_insert(port));
            };
            Tie::Global(known.name.clone())
        };
        nets.iter().enumerate().map(tie).collect()
    }

    /// A cell for which everything is as in the call at hand.
    fn known_cell(&mut self, key: &Key, frame: usize) -> Result<Option<usize>, Diagnostic> {
        let Some(known) = self.cells.as_ref().and_then(|cells| cells.known.get(key)) else {
            return Ok(None);
        };
        if known.len() >= MAX_VARIANTS {
            return fail(code::TOO_LARGE, "too many cells differ", start_of(SourceId(0)));
        }
        for number in known.clone() {
            let Some(cells) = &mut self.cells else { return Ok(None) };
            // Put back below: looking for parameters needs all of the reader.
            let free = std::mem::take(&mut cells.found[number].free);
            let is_same = free.iter().all(|(name, size)| {
                let here = self.meaning(name, frame);
                here.as_ref().map(Exact::new) == size.as_ref().map(Exact::new)
            });
            if let Some(cells) = &mut self.cells {
                cells.found[number].free = free;
            }
            if is_same {
                return Ok(Some(number));
            }
        }
        Ok(None)
    }

    /// Reads the inside of a call as a circuit of its own.
    fn read_cell(
        &mut self,
        call: &Called<'_>,
        ties: &[Tie],
        key: Key,
    ) -> Result<usize, Diagnostic> {
        // Classes and warnings belong to the whole netlist.
        let fresh = Circuit {
            classes: std::mem::take(&mut self.circuit.classes),
            warnings: std::mem::take(&mut self.circuit.warnings),
            ..Circuit::default()
        };
        let mut outer = std::mem::replace(&mut self.circuit, fresh);
        let names = self.globals.keys().map(|name| (name.clone(), None)).collect();
        let globals = std::mem::replace(&mut self.globals, names);
        let inner = self.frames.len();
        let around = self.cells.replace(Cells::default()).unwrap_or_default();
        let Cells { room, found, known, mut borders, calls, inside, deepest } = around;
        borders.push(Border { frame: inner, free: HashMap::new() });
        let (deepest_here, rest) = (call.depth, Cells::default());
        self.cells = Some(Cells { room, found, known, borders, deepest: deepest_here, ..rest });

        self.frames.push(Frame::new(String::new(), Some(call.frame), Some(0)));
        self.enter(inner, &call.cell, &call.given);
        let ports = self.ports(inner, &call.cell, ties);
        self.body(inner, &call.cell.body, call.depth + 1);
        self.frames.truncate(inner);

        outer.classes = std::mem::take(&mut self.circuit.classes);
        outer.warnings = std::mem::take(&mut self.circuit.warnings);
        let circuit = std::mem::replace(&mut self.circuit, outer);
        self.globals = globals;
        let name = self.rules.common_name(self.side, &call.cell.name.text).to_owned();
        let pins = pins(&circuit, ports);
        let Some(cells) = &mut self.cells else { return Ok(0) };
        let height = cells.deepest - call.depth;
        let free = cells.borders.pop().map(|border| border.free).unwrap_or_default();
        let devices = circuit.devices.len() + cells.inside;
        let read = 1 + circuit.devices.len() + cells.calls.len();
        let Some(room) = cells.room.checked_sub(read) else {
            return fail(code::TOO_LARGE, "too many cells differ", call.element.span);
        };
        cells.room = room;
        let sheet = Sheet { circuit, calls: std::mem::take(&mut cells.calls), devices };
        (cells.calls, cells.inside, cells.deepest) = (calls, inside, deepest);
        cells.found.push(Cell { name, sheet, pins, height, free });
        let number = cells.found.len() - 1;
        cells.known.entry(key).or_default().push(number);
        Ok(number)
    }

    /// Makes the nets at the ports of a cell. Returns them with their numbers and labels.
    fn ports(&mut self, inner: usize, cell: &Subcircuit, ties: &[Tie]) -> Vec<Pin> {
        let mut nets = Vec::new();
        let mut pins: Vec<Pin> = Vec::new();
        for (at, (port, tie)) in super::ports(cell).zip(ties).enumerate() {
            let label = pin_name(port);
            let net = match tie {
                Tie::Global(name) => self.global(name),
                Tie::Port(first) if *first < at => {
                    let net = nets[*first];
                    // Several ports at one net have the first name of the alphabet.
                    if let Some(pin) = pins.iter_mut().find(|pin| pin.net == net)
                        && label < pin.label
                    {
                        pin.label = label;
                    }
                    net
                }
                Tie::Port(_) => {
                    let net = self.new_net(port.clone(), true, false);
                    pins.push(Pin { net, label, source: Source::Port(at) });
                    net
                }
            };
            nets.push(net);
            self.frames[inner].nets.insert(port.clone(), net);
        }
        pins
    }
}

/// All pins of a cell: those at ports, and the nets of `.global` that it mentions. The labels of
/// both never agree.
fn pins(circuit: &Circuit, mut pins: Vec<Pin>) -> Vec<Pin> {
    pins.iter_mut().for_each(|pin| pin.label.insert_str(0, "port "));
    let globals = circuit.nets.iter().enumerate().filter(|(_, net)| net.is_global);
    pins.extend(globals.map(|(net, known)| Pin {
        net,
        label: format!("global {}", pin_name(&known.name)),
        source: Source::Global(known.name.clone()),
    }));
    pins
}
