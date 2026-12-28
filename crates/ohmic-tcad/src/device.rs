//! `D` with a model of the type `numd` and `Q` with one of the type `nbjt`: a row of nodes with
//! a contact at each end, and the base in between.
//!
//! The potential and the two concentrations of every inner node are unknowns of the
//! circuit. `DESIGN.md` tells why, and why an operating point is solved here first.

use std::sync::Arc;

use ohmic_base::{MatrixSlot, SimResult, StateSlot, Unknown};
use ohmic_device::{
    ChargeSlot, DeviceModel, ElementSpec, EvalContext, Layout, Options, Stamps, Tunable,
};
use ohmic_models::kit::{
    InstanceTemperature, Reader, above_zero, device_error, multiplier, terminals,
};

use crate::description::{Description, Shape};
use crate::solve::{Bias, Flow, Limits, dot, into_contacts, largest};
use crate::structure::{
    BASE, Contacts, ELECTRONS, FIRST, HOLES, LAST, POTENTIAL, Point, Structure, Supply,
};

/// Zero degrees Celsius in kelvin.
const CELSIUS: f64 = 273.15;
/// A current that is never too much for one iteration, in A/cm2.
const FREE_CURRENT: f64 = 1.0;
/// How many times the expected current one iteration may have, and how that grows as long as
/// the circuit insists on the same voltages.
const CAUTION: f64 = 2.0;
const PATIENCE: f64 = 10.0;

/// How far a voltage may be from the one that belongs to a current, in volts.
const CLOSE_VOLTAGE: f64 = 1e-7;

/// The matrix entries of the equations of one node: by neighbour, equation and unknown.
type Slots = [[[MatrixSlot; 3]; 3]; 3];
/// A number for two contacts, the rows, by the voltage of each, the columns.
type Square = [[f64; 2]; 2];

/// Where the current of the contacts at the ends goes.
#[derive(Clone, Debug)]
struct Probe {
    /// The edge of the mesh whose current it is.
    edge: usize,
    /// For the first and the last contact the entries by the unknowns of the two nodes.
    slots: [[[MatrixSlot; 3]; 2]; 2],
    /// The displacement current from the first node to the last, in amperes. As an unknown
    /// inside the device it is integrated like the charges there, whose sum it completes.
    displacement: Unknown,
    /// The entries of its equation, by itself and by the potentials of the two nodes.
    by_itself: MatrixSlot,
    by_potential: [MatrixSlot; 2],
    /// Its entries in the equations of the contacts.
    at_ends: [MatrixSlot; 2],
}

/// Entries of the current into the base, by its voltage, the potential of its node and the
/// majority carriers there.
#[derive(Clone, Debug)]
struct BaseSlots {
    /// The equation of these carriers.
    node: MatrixSlot,
    base: [MatrixSlot; 3],
    /// The current leaves again through the first contact.
    first: [MatrixSlot; 3],
}

/// The equations at one temperature.
#[derive(Debug)]
struct State {
    structure: Structure,
    equilibrium: Vec<Point>,
}

/// What the last static solution was. Per cm2, and for the contacts other than the one that
/// voltages count from.
#[derive(Clone, Copy, Debug, Default)]
struct Memory {
    volts: [f64; 2],
    currents: [f64; 2],
    slopes: Square,
    /// The voltages that the circuit had, and how much current it was allowed.
    wanted: [f64; 2],
    patience: f64,
}

/// How many numbers these are.
const MEMORY: usize = 11;

impl Memory {
    fn to_array(self) -> [f64; MEMORY] {
        let Self { volts: [a, b], currents: [c, d], slopes: [[e, f], [g, h]], .. } = self;
        let Self { wanted: [i, j], patience, .. } = self;
        [a, b, c, d, e, f, g, h, i, j, patience]
    }

    fn from_array([a, b, c, d, e, f, g, h, i, j, patience]: [f64; MEMORY]) -> Self {
        Self { volts: [a, b], currents: [c, d], slopes: [[e, f], [g, h]], wanted: [i, j], patience }
    }

    /// How many times the expected current is allowed at the voltages `wanted`.
    fn patience(&self, wanted: [f64; 2]) -> f64 {
        let moved = largest(&[wanted[0] - self.wanted[0], wanted[1] - self.wanted[1]]);
        if moved > CLOSE_VOLTAGE { CAUTION } else { (PATIENCE * self.patience).min(f64::MAX) }
    }

    /// The current that the last solution makes one expect at the free contacts and at the
    /// reference.
    fn expected(&self, wanted: [f64; 2]) -> [f64; 3] {
        let step = [wanted[0] - self.volts[0], wanted[1] - self.volts[1]];
        let [a, b] = [0, 1].map(|row| {
            self.currents[row] + self.slopes[row][0] * step[0] + self.slopes[row][1] * step[1]
        });
        [a, b, a + b]
    }
}

/// A device in one dimension.
#[derive(Clone, Debug)]
pub(crate) struct Device {
    name: String,
    shape: Shape,
    description: Arc<Description>,
    area: f64,
    multiplier: f64,
    temperature: InstanceTemperature,
    /// The voltages for a start from initial conditions, by contact.
    initial: [Option<f64>; 3],
    state: Arc<State>,
    contacts: [Unknown; 3],
    inner: Vec<[Unknown; 3]>,
    slots: Vec<Slots>,
    probe: Probe,
    base: Option<BaseSlots>,
    /// The electrons and holes that came since equilibrium.
    stored: [ChargeSlot; 2],
    memory: [StateSlot; MEMORY],
    /// The inner nodes of that solution, from the reference.
    last: Vec<[StateSlot; 3]>,
}

/// Where the equations are evaluated.
struct Place {
    bias: Bias,
    /// From there to the present unknowns.
    offsets: Vec<Point>,
    base_offset: f64,
    is_limited: bool,
}

impl State {
    fn new(
        name: &str,
        description: &Description,
        temperature: &InstanceTemperature,
    ) -> SimResult<Self> {
        let heating = temperature.heating(name, description.nominal)?;
        let structure = Structure::new(description, heating.actual, heating.nominal);
        let equilibrium = structure
            .equilibrium()
            .ok_or_else(|| device_error(name, "found no equilibrium for this doping"))?;
        Ok(Self { structure, equilibrium })
    }
}

impl Shape {
    /// The contacts whose voltages count from the [`reference`](Self::reference), in the order
    /// of the numbers in the names of quantities.
    fn free(self) -> &'static [usize] {
        match self {
            Self::Diode => &[FIRST],
            Self::Transistor => &[LAST, BASE],
        }
    }

    /// The contacts that one number each in [`Memory::expected`] is for. The base of a diode,
    /// which it does not have, takes no current.
    fn in_order(self) -> [usize; 3] {
        match self {
            Self::Diode => [FIRST, BASE, LAST],
            Self::Transistor => [LAST, BASE, FIRST],
        }
    }

    fn reference(self) -> usize {
        match self {
            Self::Diode => LAST,
            Self::Transistor => FIRST,
        }
    }
}

/// What an element says about its contacts: their nodes and their voltages at the start.
fn read_contacts(
    spec: &ElementSpec,
    shape: Shape,
    reader: &mut Reader<'_>,
) -> SimResult<([Unknown; 3], [Option<f64>; 3])> {
    if shape == Shape::Diode {
        let [anode, cathode] = terminals(spec)?;
        return Ok(([anode, cathode, Unknown::GROUND], [reader.number(&["ic"])?, None, None]));
    }
    let [collector, base, emitter] = terminals(spec)?;
    let list = reader.list("ic", 2)?;
    let base_voltage = reader.number(&["icvbe"])?.or(list.first().copied());
    let voltage = reader.number(&["icvce"])?.or(list.get(1).copied());
    Ok(([emitter, collector, base], [None, voltage, base_voltage]))
}

impl Device {
    pub(crate) fn new(
        spec: &ElementSpec,
        shape: Shape,
        description: Arc<Description>,
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let (contacts, initial) = read_contacts(spec, shape, &mut reader)?;
        let area = reader.positive(&["area"], 1.0)?;
        let multiplier = reader.positive(&["m"], 1.0)?;
        reader.flag("off")?;
        let mut temperature = InstanceTemperature::read(&mut reader)?;
        reader.finish(&[])?;
        temperature.update(&spec.name, options)?;
        let state = State::new(&spec.name, &description, &temperature)?;
        let count = state.structure.len() - 2;
        let unknown = |layout: &mut dyn Layout, kind: &str, at: usize| {
            layout.branch(&format!("{}#{kind}{at}", spec.name))
        };
        let inner: Vec<[Unknown; 3]> =
            (1..=count).map(|at| ["psi", "n", "p"].map(|kind| unknown(layout, kind, at))).collect();
        // Carriers adapt to a field within less than a picosecond.
        inner.iter().flat_map(|node| &node[ELECTRONS..]).for_each(|row| layout.settle_fast(*row));
        let ends = [contacts[FIRST], contacts[LAST]];
        let slots = (0..count)
            .map(|at| node_slots(layout, ends, &inner, at, description.effects.avalanche))
            .collect();
        let edge = state.structure.emptiest_edge(&state.equilibrium);
        let displacement = layout.branch(&format!("{}#displacement", spec.name));
        layout.settle_fast(displacement);
        let probe = Probe::new(layout, ends, &inner, edge, displacement);
        let base = description.base.map(|base| {
            let supply = state.structure.supply(&state.equilibrium, 0.0);
            BaseSlots::new(layout, contacts, inner[base.node - 1], supply.carrier)
        });
        let stored = [ELECTRONS, HOLES].map(|carrier| {
            let controls: Vec<_> =
                inner.iter().map(|node| [node[carrier], Unknown::GROUND]).collect();
            layout.charge(&controls)
        });
        Ok(Self {
            name: spec.name.clone(),
            shape,
            description,
            area,
            multiplier,
            temperature,
            initial,
            state: Arc::new(state),
            contacts,
            last: inner.iter().map(|_| std::array::from_fn(|_| layout.state())).collect(),
            inner,
            slots,
            probe,
            base,
            stored,
            memory: std::array::from_fn(|_| layout.state()),
        })
    }

    fn refresh(&mut self) -> SimResult<()> {
        self.state = Arc::new(State::new(&self.name, &self.description, &self.temperature)?);
        Ok(())
    }

    /// The cross section in cm2.
    fn section(&self) -> f64 {
        self.description.area * self.area * self.multiplier
    }

    /// The voltages of the contacts. A start from initial conditions may give others.
    fn volts(&self, cx: &EvalContext<'_>) -> Contacts {
        let mut volts = self.contacts.map(|contact| cx.at(contact));
        if cx.from_initial_conditions {
            let reference = volts[self.shape.reference()];
            for (volts, initial) in volts.iter_mut().zip(self.initial) {
                *volts = initial.map_or(*volts, |initial| reference + initial);
            }
        }
        volts
    }

    /// The same from the reference to the other contacts. Zero for the base of a diode, which
    /// it does not have.
    fn relative(&self, volts: Contacts) -> Contacts {
        let mut relative = [0.0; 3];
        for contact in self.shape.free() {
            relative[*contact] = volts[*contact] - volts[self.shape.reference()];
        }
        relative
    }

    /// The values of the contacts other than the reference.
    fn free(&self, values: Contacts) -> [f64; 2] {
        let mut free = [0.0; 2];
        for (place, contact) in free.iter_mut().zip(self.shape.free()) {
            *place = values[*contact];
        }
        free
    }

    /// All nodes at the present unknowns.
    fn present(&self, cx: &EvalContext<'_>) -> Bias {
        let volts = self.volts(cx);
        let mut points = Vec::with_capacity(self.inner.len() + 2);
        let contact = |contact: usize| {
            let known = self.state.equilibrium[contact * (self.inner.len() + 1)];
            [known[POTENTIAL] + volts[contact], known[ELECTRONS], known[HOLES]]
        };
        points.push(contact(FIRST));
        points.extend(self.inner.iter().map(|node| node.map(|unknown| cx.at(unknown))));
        points.push(contact(LAST));
        Bias { points, volts }
    }

    fn remembered(&self, cx: &EvalContext<'_>) -> Memory {
        Memory::from_array(self.memory.map(|slot| cx.state[slot.index()]))
    }

    /// The static solution at the present voltages, or at the closest ones that were found
    /// and do not need far more current than the last solution makes one expect.
    fn at_rest(&self, cx: &EvalContext<'_>, present: &Bias) -> (Bias, bool) {
        let State { structure, equilibrium } = &*self.state;
        let iterations = self.description.iterations;
        let relative = self.relative(present.volts);
        let is_free = cx.first_iteration || cx.from_initial_conditions;
        let mut currents = [f64::INFINITY; 3];
        if !is_free {
            let (memory, wanted) = (self.remembered(cx), self.free(relative));
            let expected = memory.expected(wanted);
            for (contact, current) in self.shape.in_order().into_iter().zip(expected) {
                currents[contact] = memory.patience(wanted) * current.abs().max(FREE_CURRENT);
            }
        }
        let limits = Limits { iterations, currents, edge: self.probe.edge };
        let is_guess = |(at, point): (usize, &Point)| !structure.lacks_carriers(at, point);
        if !cx.first_iteration && present.points.iter().enumerate().all(is_guess) {
            let mut state = present.clone();
            if structure.settle(&mut state, iterations) && structure.is_within(&state, limits) {
                return (state, false);
            }
            // At a breakdown the circuit decides about the current, not about the voltage.
            let current = structure.flow(present, limits.edge).total.current;
            let mut direction = [0.0; 3];
            direction[self.shape.free()[0]] = 1.0;
            if current.abs() > FREE_CURRENT
                && current.abs() <= currents[LAST]
                && let Some(found) = structure.at_current(present, current, direction, limits)
                && structure.is_within(&found, limits)
            {
                let distance = largest(&less(found.volts, present.volts));
                return (found, distance > CLOSE_VOLTAGE);
            }
        }
        let mut bias = self
            .resume(cx, relative, limits)
            .unwrap_or_else(|| structure.bias(equilibrium, relative, limits));
        let is_limited = bias.volts != relative;
        let common = present.volts[self.shape.reference()];
        bias.points.iter_mut().for_each(|point| point[POTENTIAL] += common);
        bias.volts = bias.volts.map(|voltage| voltage + common);
        (bias, is_limited)
    }

    /// Goes from the last static state towards voltages from the reference, as far as `limits`
    /// allow. On the way there may be as much current as there was.
    fn resume(&self, cx: &EvalContext<'_>, wanted: Contacts, limits: Limits) -> Option<Bias> {
        if cx.first_iteration {
            return None;
        }
        let State { structure, equilibrium } = &*self.state;
        let mut start = Bias { points: equilibrium.clone(), volts: [0.0; 3] };
        for (contact, known) in self.shape.free().iter().zip(self.remembered(cx).volts) {
            start.volts[*contact] = known;
        }
        let last = equilibrium.len() - 1;
        for (contact, at) in [(FIRST, 0), (LAST, last)] {
            start.points[at][POTENTIAL] += start.volts[contact];
        }
        for (point, slots) in start.points[1..].iter_mut().zip(&self.last) {
            *point = slots.map(|slot| cx.state[slot.index()]);
        }
        let limits = structure.at_least(&start, limits);
        structure.approach(start, wanted, limits).ok()
    }

    /// Keeps what [`at_rest`](Self::at_rest) needs next time.
    fn remember(&self, cx: &EvalContext<'_>, bias: &Bias, out: &mut Stamps<'_>) {
        let flow = self.state.structure.flow(bias, self.probe.edge);
        let currents = into_contacts(flow.total.current, flow.supply.current);
        let wanted = self.free(self.relative(self.volts(cx)));
        let memory = Memory {
            volts: self.free(self.relative(bias.volts)),
            currents: self.free(currents),
            slopes: self.admittance(bias).map_or([[0.0; 2]; 2], |[slopes, _]| slopes),
            wanted,
            patience: if cx.first_iteration {
                CAUTION
            } else {
                self.remembered(cx).patience(wanted)
            },
        };
        for (slot, value) in self.memory.into_iter().zip(memory.to_array()) {
            out.save(slot, value);
        }
        let common = bias.volts[self.shape.reference()];
        for (slots, point) in self.last.iter().zip(&bias.points[1..]) {
            let values = [point[POTENTIAL] - common, point[ELECTRONS], point[HOLES]];
            slots.iter().zip(values).for_each(|(slot, value)| out.save(*slot, value));
        }
    }

    /// Chooses where to evaluate.
    fn place(&self, cx: &EvalContext<'_>) -> Place {
        let present = self.present(cx);
        let (bias, is_limited) = if cx.at_rest || cx.first_iteration || cx.from_initial_conditions {
            self.at_rest(cx, &present)
        } else {
            (present.clone(), false)
        };
        if cx.from_initial_conditions {
            let offsets = vec![[0.0; 3]; present.points.len()];
            return Place { bias, offsets, base_offset: 0.0, is_limited };
        }
        let offsets = present.points.iter().zip(&bias.points).map(|(a, b)| less(*a, *b)).collect();
        let base_offset = present.volts[BASE] - bias.volts[BASE];
        Place { bias, offsets, base_offset, is_limited }
    }

    /// Adds the equations of the inner nodes without their charges.
    fn stamp_rows(&self, place: &Place, out: &mut Stamps<'_>) {
        let section = self.section();
        let factors = [1.0, section, section];
        let rows = self.state.structure.rows(&place.bias.points, place.bias.volts[BASE]);
        for (at, (row, slots)) in rows.iter().zip(&self.slots).enumerate() {
            for (equation, factor) in factors.into_iter().enumerate() {
                let mut value = row.value[equation];
                for (block, offset) in place.offsets[at..at + 3].iter().enumerate() {
                    let slopes = &row.slopes[block][equation];
                    value += dot(slopes, offset);
                    for (slot, slope) in slots[block][equation].iter().zip(slopes) {
                        out.add_g(*slot, factor * slope);
                    }
                }
                out.add_f(self.inner[at][equation], factor * value);
            }
        }
    }

    /// Adds the charges of the inner nodes.
    fn stamp_charges(&self, place: &Place, out: &mut Stamps<'_>) {
        let State { structure, equilibrium } = &*self.state;
        for (carrier, stored) in [ELECTRONS, HOLES].into_iter().zip(self.stored) {
            let mut slopes = Vec::with_capacity(self.inner.len());
            let mut sum = 0.0;
            for (at, node) in (1..).zip(&self.inner) {
                let unit = self.section() * structure.unit_charge(at);
                let present = place.bias.points[at][carrier] + place.offsets[at][carrier];
                out.add_q(node[carrier], unit * present);
                out.add_c(self.slots[at - 1][1][carrier][carrier], unit);
                sum += unit * (present - equilibrium[at][carrier]);
                slopes.push(unit);
            }
            out.store(stored, sum, &slopes);
        }
    }

    /// Adds the current through the ends.
    fn stamp_ends(&self, place: &Place, flow: &Flow, displacement: f64, out: &mut Stamps<'_>) {
        let (section, probe) = (self.section(), &self.probe);
        let total = &flow.total;
        let current = total.current + flow.changes(&place.offsets);
        let charge = total.charge + flow.displaces(&place.offsets);
        for (end, sign) in [(FIRST, section), (LAST, -section)] {
            let slots = &probe.slots[end];
            out.add_f(self.contacts[end], sign * current);
            for (slots, slopes) in slots.iter().zip(&total.current_by) {
                for (slot, slope) in slots.iter().zip(slopes) {
                    out.add_g(*slot, sign * slope);
                }
            }
        }
        out.add_f(probe.displacement, displacement);
        out.add_g(probe.by_itself, 1.0);
        out.add_q(probe.displacement, -section * charge);
        for (end, sign) in [(FIRST, 1.0), (LAST, -1.0)] {
            out.add_f(self.contacts[end], sign * displacement);
            out.add_g(probe.at_ends[end], sign);
            out.add_c(probe.by_potential[end], -sign * section * total.charge_slope);
        }
    }

    /// Adds the current into the base, also what the equation of its node lacks.
    fn stamp_base(&self, place: &Place, supply: &Supply, slots: &BaseSlots, out: &mut Stamps<'_>) {
        let section = self.section();
        let Supply { node, carrier, by_voltage, by_potential, by_carrier, .. } = *supply;
        let offset = place.offsets[node];
        let current = supply.current
            + by_voltage * place.base_offset
            + by_potential * offset[POTENTIAL]
            + by_carrier * offset[carrier];
        for (contact, slots, sign) in
            [(BASE, &slots.base, section), (FIRST, &slots.first, -section)]
        {
            out.add_f(self.contacts[contact], sign * current);
            for (slot, slope) in slots.iter().zip([by_voltage, by_potential, by_carrier]) {
                out.add_g(*slot, sign * slope);
            }
        }
        let factor = section * supply.sign() * by_voltage;
        out.add_f(self.inner[node - 1][carrier], factor * place.base_offset);
        out.add_g(slots.node, factor);
    }

    /// Conductances and capacitances per cm2 between the free contacts.
    fn admittance(&self, bias: &Bias) -> Option<[Square; 2]> {
        let structure = &self.state.structure;
        let flow = structure.flow(bias, self.probe.edge);
        let mut found = [[[0.0; 2]; 2]; 2];
        for (column, contact) in self.shape.free().iter().enumerate() {
            let mut step = [0.0; 3];
            step[*contact] = 1.0;
            let [still, moving] = structure.response(bias, step)?;
            let still_currents =
                into_contacts(flow.changes(&still), flow.supplies(&still, step[BASE]));
            let moving_currents = into_contacts(
                flow.changes(&moving) + flow.displaces(&still),
                flow.supplies(&moving, 0.0),
            );
            for (part, currents) in found.iter_mut().zip([still_currents, moving_currents]) {
                for (row, value) in part.iter_mut().zip(self.free(currents)) {
                    row[column] = value;
                }
            }
        }
        Some(found)
    }

    /// A quantity of a static state.
    fn quantity(&self, name: &str, bias: &Bias) -> Option<f64> {
        let section = self.section();
        let currents = || {
            let flow = self.state.structure.flow(bias, self.probe.edge);
            into_contacts(flow.total.current, flow.supply.current).map(|current| section * current)
        };
        let names: &[&str] = match self.shape {
            Shape::Diode => &["id", "", ""],
            Shape::Transistor => &["ie", "ic", "ib"],
        };
        if let Some(contact) = names.iter().position(|known| *known == name) {
            return Some(currents()[contact]);
        }
        match (self.shape, name) {
            (Shape::Diode, "i" | "c") => return Some(currents()[FIRST]),
            (_, "p") => {
                let volts = bias.volts;
                return Some(currents().iter().zip(volts).map(|(i, v)| i * v).sum());
            }
            _ => {}
        }
        let (part, row, column) = match (self.shape, name) {
            (Shape::Diode, "gd") => (0, 0, 0),
            (Shape::Diode, "cd") => (1, 0, 0),
            _ => square_place(name)?,
        };
        let Some(admittance) = self.admittance(bias) else { return Some(f64::NAN) };
        Some(if self.shape == Shape::Diode {
            // Of two terminals, each current is the opposite of the other.
            let sign = if row == column { section } else { -section };
            sign * admittance[part][0][0]
        } else {
            section * admittance[part][row][column]
        })
    }
}

/// What a name such as `g12` or `c21` means: conductance or capacitance, row and column.
fn square_place(name: &str) -> Option<(usize, usize, usize)> {
    let (kind, place) = name.split_at_checked(1)?;
    let part = ["g", "c"].iter().position(|known| *known == kind)?;
    let places = [("11", 0, 0), ("12", 0, 1), ("21", 1, 0), ("22", 1, 1)];
    places.iter().find(|(known, ..)| *known == place).map(|(_, row, column)| (part, *row, *column))
}

fn less(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|place| a[place] - b[place])
}

/// Entries of the matrix for the equations of an inner node, which counts from 0. The
/// carriers of the contacts are known, and only the avalanche joins electrons with the
/// holes of a neighbour.
fn node_slots(
    layout: &mut dyn Layout,
    ends: [Unknown; 2],
    inner: &[[Unknown; 3]],
    at: usize,
    has_avalanche: bool,
) -> Slots {
    std::array::from_fn(|block| {
        std::array::from_fn(|equation| {
            std::array::from_fn(|unknown| {
                let is_used = match (equation, unknown) {
                    (POTENTIAL, POTENTIAL) => true,
                    (POTENTIAL, _) => block == 1,
                    (_, POTENTIAL) => true,
                    _ => block == 1 || equation == unknown || has_avalanche,
                };
                match column(ends, inner, at + block, unknown) {
                    Some(column) if is_used => layout.entry(inner[at][equation], column),
                    _ => MatrixSlot::DISCARD,
                }
            })
        })
    })
}

/// The unknown of the circuit for one of a node, if it is not constant. Nodes count from
/// the first contact.
fn column(
    ends: [Unknown; 2],
    inner: &[[Unknown; 3]],
    node: usize,
    unknown: usize,
) -> Option<Unknown> {
    let contact = |end: Unknown| (unknown == POTENTIAL).then_some(end);
    match node.checked_sub(1) {
        None => contact(ends[0]),
        Some(at) => inner.get(at).map_or_else(|| contact(ends[1]), |node| Some(node[unknown])),
    }
}

impl Probe {
    fn new(
        layout: &mut dyn Layout,
        ends: [Unknown; 2],
        inner: &[[Unknown; 3]],
        edge: usize,
        displacement: Unknown,
    ) -> Self {
        let slots = ends.map(|end| {
            // Nothing is added here, but the terminals are connected.
            ends.iter().for_each(|other| {
                layout.entry(end, *other);
            });
            [edge, edge + 1].map(|node| {
                std::array::from_fn(|unknown| match column(ends, inner, node, unknown) {
                    Some(column) => layout.entry(end, column),
                    None => MatrixSlot::DISCARD,
                })
            })
        });
        let potential = |node| {
            let known = column(ends, inner, node, POTENTIAL);
            known.map_or(MatrixSlot::DISCARD, |column| layout.entry(displacement, column))
        };
        Self {
            edge,
            slots,
            displacement,
            by_potential: [edge, edge + 1].map(potential),
            by_itself: layout.entry(displacement, displacement),
            at_ends: ends.map(|end| layout.entry(end, displacement)),
        }
    }
}

impl BaseSlots {
    /// `node` has the unknowns of the node of the base.
    fn new(
        layout: &mut dyn Layout,
        contacts: [Unknown; 3],
        node: [Unknown; 3],
        carrier: usize,
    ) -> Self {
        let base = contacts[BASE];
        // This connects the base with the ends, too, where nothing is added.
        for end in [contacts[FIRST], contacts[LAST]] {
            layout.entry(end, base);
            layout.entry(base, end);
        }
        let columns = [base, node[POTENTIAL], node[carrier]];
        Self {
            node: layout.entry(node[carrier], base),
            base: columns.map(|column| layout.entry(base, column)),
            first: columns.map(|column| layout.entry(contacts[FIRST], column)),
        }
    }
}

impl DeviceModel for Device {
    /// During a time step, nothing here holds back an iteration that runs away.
    fn is_unlimited(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        let before = (self.temperature.kelvin(), self.temperature.nominal);
        self.temperature.update(&self.name, options)?;
        if before == (self.temperature.kelvin(), self.temperature.nominal) {
            return Ok(());
        }
        self.refresh()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let place = self.place(cx);
        out.limited |= place.is_limited;
        if cx.at_rest {
            self.remember(cx, &place.bias, out);
        }
        self.stamp_rows(&place, out);
        let flow = self.state.structure.flow(&place.bias, self.probe.edge);
        self.stamp_ends(&place, &flow, cx.at(self.probe.displacement), out);
        if let Some(slots) = &self.base {
            self.stamp_base(&place, &flow.supply, slots, out);
        }
        if !cx.at_rest {
            self.stamp_charges(&place, out);
        }
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        match name {
            "area" => self.area = above_zero(&self.name, name, value)?,
            "m" => self.multiplier = above_zero(&self.name, name, value)?,
            _ => {
                let mut next = self.clone();
                if !next.temperature.set(name, value) {
                    return Ok(false);
                }
                next.refresh()?;
                *self = next;
            }
        }
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        let mut list = vec![Tunable::new("area", self.area)];
        list.extend(multiplier(self.multiplier));
        list.push(Tunable::new("temp", self.temperature.kelvin() - CELSIUS));
        list
    }

    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let volts = self.relative(self.volts(cx));
        match (self.shape, name) {
            (_, "area") => return Some(self.area),
            (_, "m") => return Some(self.multiplier),
            (_, "temp") => return Some(self.temperature.kelvin() - CELSIUS),
            (Shape::Diode, "vd") => return Some(volts[FIRST]),
            (Shape::Transistor, "vbe") => return Some(volts[BASE]),
            (Shape::Transistor, "vce") => return Some(volts[LAST]),
            (Shape::Transistor, "vbc") => return Some(volts[BASE] - volts[LAST]),
            _ => {}
        }
        // Results have no unknowns of the inner nodes. At rest they follow from the voltages,
        // but during a transient analysis they depend on the past.
        if cx.transient {
            return None;
        }
        let State { structure, equilibrium } = &*self.state;
        let iterations = self.description.iterations;
        let limits = Limits { iterations, currents: [f64::INFINITY; 3], edge: self.probe.edge };
        let bias = structure.bias(equilibrium, volts, limits);
        if bias.volts != volts {
            return Some(f64::NAN);
        }
        self.quantity(name, &bias)
    }
}
