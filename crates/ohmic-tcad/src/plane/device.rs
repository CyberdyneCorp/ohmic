//! An element whose model is a device in two dimensions.
//!
//! The potential and the two concentrations of every inner node are unknowns of the circuit,
//! as in one dimension. At rest the circuit does not see their equations: the device solves
//! these alone, and says how the solution follows the voltages of the contacts.

use std::sync::Arc;

use ohmic_base::{MatrixSlot, SimResult, StateSlot, Unknown};
use ohmic_device::{
    ChargeSlot, DeviceModel, ElementSpec, EvalContext, Layout, Options, Stamps, Tunable,
};
use ohmic_models::kit::{InstanceTemperature, Reader, above_zero, device_error, multiplier};

use crate::local::{ELECTRONS, HOLES, POTENTIAL};
use crate::plane::kind::{Kind, Quantity};
use crate::plane::layers::Across;
use crate::plane::memory::{CAUTION, MEMORY, Memory};
use crate::plane::network::{Contacts, Entry, MOST_CONTACTS, Network};
use crate::plane::section::Section;
use crate::plane::statics::{Answer, Bias, End, Limits, Statics};
use crate::plane::system::System;

/// Zero degrees Celsius in kelvin.
const CELSIUS: f64 = 273.15;
/// How many unknowns a node may have.
const UNKNOWNS: usize = 3;
/// The names of the unknowns of a node.
const NAMES: [&str; UNKNOWNS] = ["psi", "n", "p"];

/// An inner node as the circuit knows it.
#[derive(Clone, Debug)]
struct Inside {
    node: usize,
    /// Those that the node has.
    unknowns: Vec<Unknown>,
    /// The entries of each equation by its own unknown.
    diagonal: Vec<MatrixSlot>,
    /// The entries of each equation by the voltages of the contacts.
    by_contact: Vec<Vec<MatrixSlot>>,
    /// The last static solution, with potentials from the origin.
    last: Vec<StateSlot>,
}

/// Rounding errors of a carrier beside many of the other kind, as a share of these. They may
/// exceed the tolerance of the circuit, which knows nothing about concentrations.
const ROUNDING: f64 = 1e-14;

/// Where the current into a contact goes.
#[derive(Clone, Debug)]
struct Probe {
    contact: usize,
    /// The displacement current into the contact in amperes. As an unknown inside the device it
    /// is integrated like the charges there, whose sum it completes.
    displacement: Unknown,
    by_itself: MatrixSlot,
    /// Its entries in the equations of the contact and of the origin.
    at_contacts: [MatrixSlot; 2],
    /// For each edge of the cut and each of its ends the entries by the unknowns there, in the
    /// equations of the contact and of the origin, and by the potential in its own.
    edges: Vec<[EndSlots; 2]>,
    /// The same for each edge by the four potentials of every field that its mobility depends on.
    fields: Vec<Vec<[[MatrixSlot; 4]; 2]>>,
}

#[derive(Clone, Copy, Debug)]
struct EndSlots {
    currents: [[MatrixSlot; UNKNOWNS]; 2],
    charge: MatrixSlot,
}

/// A device in two dimensions.
#[derive(Clone, Debug)]
pub(crate) struct Device {
    name: String,
    kind: Kind,
    section: Arc<Section>,
    /// The size relative to the device of the description.
    area: f64,
    width: f64,
    multiplier: f64,
    temperature: InstanceTemperature,
    /// The voltages for a start from initial conditions, by contact.
    initial: [Option<f64>; MOST_CONTACTS],
    statics: Arc<Statics>,
    terminals: Vec<Unknown>,
    inside: Vec<Inside>,
    entries: Arc<Vec<Entry>>,
    /// Those of the entries in the circuit.
    slots: Vec<MatrixSlot>,
    probes: Vec<Probe>,
    /// The entries of each contact, the rows, by the voltage of each, the columns.
    between: Vec<Vec<MatrixSlot>>,
    /// The electrons and holes that came since equilibrium.
    stored: [ChargeSlot; 2],
    memory: [StateSlot; MEMORY],
}

/// Prepares a device at its temperature.
fn prepare(
    name: &str,
    section: &Section,
    temperature: &InstanceTemperature,
) -> SimResult<Arc<Statics>> {
    let heating = temperature.heating(name, section.common.nominal)?;
    let network = Network::new(section, heating.actual, heating.nominal);
    let statics = Statics::new(network)
        .ok_or_else(|| device_error(name, "found no equilibrium for this doping"))?;
    Ok(Arc::new(statics))
}

fn read_initial(kind: Kind, reader: &mut Reader<'_>) -> SimResult<[Option<f64>; MOST_CONTACTS]> {
    let mut initial = [None; MOST_CONTACTS];
    if kind == Kind::Diode {
        initial[0] = reader.number(&["ic"])?;
        return Ok(initial);
    }
    let list = reader.list("ic", kind.initial().len())?;
    for &(name, place, contact) in kind.initial() {
        initial[contact] = reader.number(&[name])?.or(list.get(place).copied());
    }
    Ok(initial)
}

/// Creates the unknowns of the inner nodes. Names count them from 1.
fn unknowns(network: &Network, name: &str, layout: &mut dyn Layout) -> Vec<Vec<Unknown>> {
    let mut number = 0;
    let mut own = |node: usize| {
        let count = network.unknowns(node);
        number += usize::from(count > 0);
        let own: Vec<Unknown> = NAMES[..count]
            .iter()
            .map(|kind| layout.branch(&format!("{name}#{kind}{number}")))
            .collect();
        // Carriers adapt to a field within less than a picosecond.
        own.iter().skip(ELECTRONS).for_each(|row| layout.settle_fast(*row));
        own
    };
    (0..network.len()).map(&mut own).collect()
}

/// Which unknown of the circuit belongs to one of a node.
struct Columns<'a> {
    network: &'a Network,
    terminals: &'a [Unknown],
    /// By node, where contacts have none.
    inner: Vec<Vec<Unknown>>,
}

impl Columns<'_> {
    /// Nothing for what is constant.
    fn of(&self, (node, unknown): (usize, usize)) -> Option<Unknown> {
        match self.network.contact_of[node] {
            Some(contact) => (unknown == POTENTIAL).then_some(self.terminals[contact]),
            None => self.inner[node].get(unknown).copied(),
        }
    }

    fn entry(&self, layout: &mut dyn Layout, row: Unknown, column: (usize, usize)) -> MatrixSlot {
        self.of(column).map_or(MatrixSlot::DISCARD, |column| layout.entry(row, column))
    }
}

impl Inside {
    fn new(layout: &mut dyn Layout, columns: &Columns<'_>, node: usize) -> Self {
        let unknowns = columns.inner[node].clone();
        let diagonal = unknowns.iter().map(|row| layout.entry(*row, *row)).collect();
        let mut by_contact = |row: &Unknown| {
            columns.terminals.iter().map(|column| layout.entry(*row, *column)).collect()
        };
        let by_contact = unknowns.iter().map(&mut by_contact).collect();
        let last = unknowns.iter().map(|_| layout.state()).collect();
        Self { node, unknowns, diagonal, by_contact, last }
    }
}

/// A place for the charge of all carriers of a type.
fn store(layout: &mut dyn Layout, inside: &[Inside], carrier: usize) -> ChargeSlot {
    let own = inside.iter().filter_map(|inside| inside.unknowns.get(carrier));
    let controls: Vec<_> = own.map(|unknown| [*unknown, Unknown::GROUND]).collect();
    layout.charge(&controls)
}

impl Probe {
    fn new(
        layout: &mut dyn Layout,
        columns: &Columns<'_>,
        statics: &Statics,
        [contact, origin]: [usize; 2],
        displacement: Unknown,
    ) -> Self {
        let rows = [contact, origin].map(|contact| columns.terminals[contact]);
        let mut end = |node: usize| EndSlots {
            currents: rows.map(|row| {
                std::array::from_fn(|unknown| columns.entry(layout, row, (node, unknown)))
            }),
            charge: columns.entry(layout, displacement, (node, POTENTIAL)),
        };
        let ends = |edge: usize| statics.network.edges[edge].ends;
        let edges =
            statics.cuts[contact].iter().map(|(edge, _)| ends(*edge).map(&mut end)).collect();
        let mut by_field = |field: Across| {
            rows.map(|row| field.nodes.map(|node| columns.entry(layout, row, (node, POTENTIAL))))
        };
        let of_edge = |(edge, _): &(usize, f64)| {
            statics.network.edges[*edge].all_fields().map(&mut by_field).collect()
        };
        let fields = statics.cuts[contact].iter().map(of_edge).collect();
        Self {
            contact,
            displacement,
            by_itself: layout.entry(displacement, displacement),
            at_contacts: rows.map(|row| layout.entry(row, displacement)),
            edges,
            fields,
        }
    }
}

impl Device {
    pub(crate) fn new(
        spec: &ElementSpec,
        kind: Kind,
        section: Arc<Section>,
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let initial = read_initial(kind, &mut reader)?;
        let area = reader.positive(&["area"], 1.0)?;
        let width = reader.positive(&["w"], 1.0)?;
        let multiplier = reader.positive(&["m"], 1.0)?;
        reader.flag("off")?;
        if kind == Kind::FieldEffect {
            reader.number(&["l"])?;
        }
        let mut temperature = InstanceTemperature::read(&mut reader)?;
        reader.finish(&[])?;
        temperature.update(&spec.name, options)?;
        let terminals = spec.terminals.clone();
        if terminals.len() != kind.contacts() {
            let message = format!("needs {} nodes", kind.contacts());
            return Err(device_error(&spec.name, message));
        }
        let statics = prepare(&spec.name, &section, &temperature)?;
        let network = &statics.network;
        let between = terminals
            .iter()
            .map(|row| terminals.iter().map(|column| layout.entry(*row, *column)).collect())
            .collect();
        let columns = Columns {
            network,
            terminals: &terminals,
            inner: unknowns(network, &spec.name, layout),
        };
        let displacements: Vec<Unknown> = (1..terminals.len())
            .map(|contact| layout.branch(&format!("{}#displacement{contact}", spec.name)))
            .collect();
        displacements.iter().for_each(|row| layout.settle_fast(*row));
        let inside: Vec<Inside> = (0..network.len())
            .filter(|node| network.contact_of[*node].is_none())
            .map(|node| Inside::new(layout, &columns, node))
            .collect();
        let entries = network.entries();
        let slots = entries
            .iter()
            .map(|entry| {
                let (node, equation) = entry.equation;
                columns.entry(layout, columns.inner[node][equation], entry.unknown)
            })
            .collect();
        let probes = displacements
            .into_iter()
            .zip((0..terminals.len()).filter(|contact| *contact != kind.origin()))
            .map(|(row, contact)| {
                Probe::new(layout, &columns, &statics, [contact, kind.origin()], row)
            })
            .collect();
        let stored = [ELECTRONS, HOLES].map(|carrier| store(layout, &inside, carrier));
        Ok(Self {
            name: spec.name.clone(),
            kind,
            area,
            width,
            multiplier,
            temperature,
            initial,
            inside,
            entries: Arc::new(entries),
            slots,
            probes,
            between,
            stored,
            memory: std::array::from_fn(|_| layout.state()),
            terminals,
            section,
            statics,
        })
    }

    fn refresh(&mut self) -> SimResult<()> {
        let mut next = prepare(&self.name, &self.section, &self.temperature)?;
        // The places of the currents in the matrix of the circuit stay.
        Arc::make_mut(&mut next).cuts.clone_from(&self.statics.cuts);
        self.statics = next;
        Ok(())
    }

    /// The width in cm.
    fn width(&self) -> f64 {
        self.section.width * self.area * self.width * self.multiplier
    }

    /// The voltages of the contacts. A start from initial conditions may give others.
    fn volts(&self, cx: &EvalContext<'_>) -> Contacts {
        let mut volts = [0.0; MOST_CONTACTS];
        for (volts, terminal) in volts.iter_mut().zip(&self.terminals) {
            *volts = cx.at(*terminal);
        }
        if cx.from_initial_conditions {
            let origin = volts[self.kind.origin()];
            for (volts, initial) in volts.iter_mut().zip(self.initial) {
                *volts = initial.map_or(*volts, |initial| origin + initial);
            }
        }
        volts
    }

    /// The same from the origin.
    fn relative(&self, mut volts: Contacts) -> Contacts {
        let origin = volts[self.kind.origin()];
        volts[..self.terminals.len()].iter_mut().for_each(|volts| *volts -= origin);
        volts
    }

    /// The state that the circuit has now, with potentials from the origin.
    fn present(&self, cx: &EvalContext<'_>) -> Bias {
        let volts = self.volts(cx);
        let origin = volts[self.kind.origin()];
        let value = |inside: &Inside, unknown: usize| {
            let value = inside.unknowns.get(unknown).map_or(0.0, |unknown| cx.at(*unknown));
            if unknown == POTENTIAL { value - origin } else { value }
        };
        self.with_inside(self.relative(volts), value)
    }

    /// A state with the voltages of its contacts and the values of its inner nodes.
    fn with_inside(&self, volts: Contacts, value: impl Fn(&Inside, usize) -> f64) -> Bias {
        let mut state = self.statics.unbiased();
        self.statics.apply(&mut state, volts);
        for inside in &self.inside {
            state.points[inside.node] = std::array::from_fn(|unknown| value(inside, unknown));
        }
        state
    }

    fn remembered(&self, cx: &EvalContext<'_>) -> Memory {
        Memory::from_array(self.memory.map(|slot| cx.state[slot.index()]))
    }

    /// The static solution at the present voltages, or at the closest ones that were found
    /// and do not need far more current than the last solution makes one expect.
    fn at_rest(&self, cx: &EvalContext<'_>, system: &mut System) -> (Bias, End) {
        let statics = &*self.statics;
        let iterations = self.section.common.iterations;
        let present = self.present(cx);
        let wanted = present.volts;
        let is_free = cx.first_iteration || cx.from_initial_conditions;
        let mut limits = Limits { iterations, currents: [f64::INFINITY; MOST_CONTACTS] };
        if !is_free {
            limits.currents = self.remembered(cx).allowed(wanted);
        }
        let is_hopeless = !is_free && self.remembered(cx).is_hopeless(wanted);
        if !(cx.first_iteration || is_hopeless || statics.lacks_carriers(&present)) {
            let mut state = present;
            if statics.settle(system, &mut state, iterations) && statics.is_within(&state, limits) {
                return (state, End::Wanted);
            }
        }
        let start = if cx.first_iteration {
            statics.unbiased()
        } else {
            let last = self.remembered(cx).volts;
            let state = self.with_inside(last, |inside, unknown| {
                inside.last.get(unknown).map_or(0.0, |slot| cx.state[slot.index()])
            });
            // On the way there may be as much current as there was.
            let currents = statics.currents(&state.points);
            for (most, current) in limits.currents.iter_mut().zip(currents) {
                *most = most.max(current.abs() * (1.0 + f64::EPSILON));
            }
            if statics.lacks_carriers(&state) { statics.unbiased() } else { state }
        };
        if is_hopeless {
            return (start, End::Nowhere);
        }
        statics.approach(system, start, wanted, limits)
    }

    /// Keeps what [`at_rest`](Self::at_rest) needs next time.
    fn remember(
        &self,
        cx: &EvalContext<'_>,
        state: &Bias,
        end: End,
        conductances: [Contacts; MOST_CONTACTS],
        out: &mut Stamps<'_>,
    ) {
        let wanted = self.relative(self.volts(cx));
        let patience = match end {
            End::Nowhere => f64::INFINITY,
            _ if cx.first_iteration => CAUTION,
            _ => self.remembered(cx).patience(wanted),
        };
        let currents = self.statics.currents(&state.points);
        let memory = Memory { volts: state.volts, currents, conductances, wanted, patience };
        for (slot, value) in self.memory.into_iter().zip(memory.to_array()) {
            out.save(slot, value);
        }
        for inside in &self.inside {
            for (slot, value) in inside.last.iter().zip(state.points[inside.node]) {
                out.save(*slot, value);
            }
        }
    }

    /// Adds how a static state follows the voltages, in place of the equations.
    fn stamp_rest(
        &self,
        cx: &EvalContext<'_>,
        state: &Bias,
        answer: &Answer,
        out: &mut Stamps<'_>,
    ) {
        let present = self.present(cx);
        let origin = self.volts(cx)[self.kind.origin()];
        let step: Contacts = std::array::from_fn(|at| present.volts[at] - state.volts[at]);
        let width = self.width();
        let currents = self.statics.currents(&state.points);
        for (row, terminal) in self.terminals.iter().enumerate() {
            let slopes = &answer.conductances[row];
            out.add_f(*terminal, width * (currents[row] + dot(slopes, &step)));
            for (slot, slope) in self.between[row].iter().zip(slopes) {
                out.add_g(*slot, width * slope);
            }
        }
        for inside in &self.inside {
            let point = &state.points[inside.node];
            for (unknown, row) in inside.unknowns.iter().enumerate() {
                // All potentials follow the origin.
                let shift = if unknown == POTENTIAL { origin } else { 0.0 };
                let slopes: Contacts = std::array::from_fn(|contact| {
                    answer.steps.get(contact).map_or(0.0, |steps| steps[inside.node][unknown])
                });
                let expected = point[unknown] + shift + dot(&slopes, &step);
                let gap = cx.at(*row) - expected;
                let is_rounding = unknown != POTENTIAL
                    && gap.abs() <= ROUNDING * (point[ELECTRONS] + point[HOLES]);
                out.add_f(*row, if is_rounding { 0.0 } else { gap });
                out.add_g(inside.diagonal[unknown], 1.0);
                for (slot, slope) in inside.by_contact[unknown].iter().zip(slopes) {
                    out.add_g(*slot, -slope);
                }
                if unknown == POTENTIAL {
                    let sum: f64 = slopes.iter().sum();
                    out.add_g(inside.by_contact[unknown][self.kind.origin()], sum - 1.0);
                }
            }
        }
        for probe in &self.probes {
            out.add_f(probe.displacement, cx.at(probe.displacement));
            out.add_g(probe.by_itself, 1.0);
        }
    }

    /// Adds the equations of the inner nodes and the currents of the contacts, with charges.
    fn stamp_moving(&self, cx: &EvalContext<'_>, state: &Bias, out: &mut Stamps<'_>) {
        let network = &self.statics.network;
        let width = self.width();
        let equations = network.equations(&state.points);
        let factors = [1.0, width, width];
        for inside in &self.inside {
            let value = &equations.values[inside.node];
            for (row, (value, factor)) in inside.unknowns.iter().zip(value.iter().zip(factors)) {
                out.add_f(*row, factor * value);
            }
        }
        for (entry, slot) in self.entries.iter().zip(&self.slots) {
            out.add_g(*slot, factors[entry.equation.1] * equations.slope(network, entry));
        }
        self.stamp_charges(state, out);
        for probe in &self.probes {
            self.stamp_probe(probe, state, cx.at(probe.displacement), out);
        }
    }

    /// Adds the charges of the inner nodes.
    fn stamp_charges(&self, state: &Bias, out: &mut Stamps<'_>) {
        let statics = &*self.statics;
        for (carrier, stored) in [ELECTRONS, HOLES].into_iter().zip(self.stored) {
            let mut slopes = Vec::with_capacity(self.inside.len());
            let mut sum = 0.0;
            for inside in self.inside.iter().filter(|inside| inside.unknowns.len() > carrier) {
                let unit = self.width() * statics.network.nodes[inside.node].unit_charge();
                let present = state.points[inside.node][carrier];
                out.add_q(inside.unknowns[carrier], unit * present);
                out.add_c(inside.diagonal[carrier], unit);
                sum += unit * (present - statics.equilibrium.points[inside.node][carrier]);
                slopes.push(unit);
            }
            out.store(stored, sum, &slopes);
        }
    }

    /// Adds the current into a contact, which leaves through the origin.
    fn stamp_probe(&self, probe: &Probe, state: &Bias, displacement: f64, out: &mut Stamps<'_>) {
        let rows = [probe.contact, self.kind.origin()].map(|contact| self.terminals[contact]);
        let mut current = displacement;
        let mut charge = 0.0;
        let own = probe.edges.iter().zip(&probe.fields);
        for (&(edge, sign), (slots, fields)) in self.statics.cuts[probe.contact].iter().zip(own) {
            let total = self.statics.network.total(edge, &state.points);
            let factor = sign * self.width();
            current += factor * total.current;
            charge += factor * total.charge;
            for ((field, slope), slots) in total.by_fields.iter().zip(fields) {
                for (slots, sign) in slots.iter().zip([factor, -factor]) {
                    for (slot, weight) in slots.iter().zip(field.weights) {
                        out.add_g(*slot, sign * slope * weight);
                    }
                }
            }
            let slopes = total.current_by.iter().zip([total.charge_slope, -total.charge_slope]);
            for (slots, (current_by, charge_slope)) in slots.iter().zip(slopes) {
                for (slots, sign) in slots.currents.iter().zip([factor, -factor]) {
                    for (slot, slope) in slots.iter().zip(current_by) {
                        out.add_g(*slot, sign * slope);
                    }
                }
                out.add_c(slots.charge, -factor * charge_slope);
            }
        }
        for ((row, slot), sign) in rows.into_iter().zip(probe.at_contacts).zip([1.0, -1.0]) {
            out.add_f(row, sign * current);
            out.add_g(slot, sign);
        }
        out.add_f(probe.displacement, displacement);
        out.add_g(probe.by_itself, 1.0);
        out.add_q(probe.displacement, -charge);
    }

    /// A quantity of a static state.
    fn quantity(&self, quantity: Quantity, state: &Bias, system: &mut System) -> Option<f64> {
        let width = self.width();
        let currents = || self.statics.currents(&state.points);
        let answer = |system: &mut System| self.statics.answer(system, state);
        Some(match quantity {
            Quantity::Voltage(plus, minus) => state.volts[plus] - state.volts[minus],
            Quantity::Current(contact) => width * currents()[contact],
            Quantity::Power => width * dot(&currents(), &state.volts),
            Quantity::Conductance(row, column) => width * answer(system)?.conductances[row][column],
            Quantity::Capacitance(row, column) => {
                let answer = answer(system)?;
                width * self.statics.capacitances(system, state, &answer)?[row][column]
            }
        })
    }
}

fn dot(a: &Contacts, b: &Contacts) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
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
        let is_static = cx.at_rest || cx.first_iteration || cx.from_initial_conditions;
        if !is_static {
            self.stamp_moving(cx, &self.present(cx), out);
            return;
        }
        let mut system = self.statics.system();
        let (state, end) = self.at_rest(cx, &mut system);
        out.limited |= end != End::Wanted;
        if cx.at_rest {
            // Without an answer the circuit gets currents that do not depend on it.
            let answer = self.statics.answer(&mut system, &state).unwrap_or_default();
            out.limited |= answer.steps.is_empty();
            self.remember(cx, &state, end, answer.conductances, out);
            self.stamp_rest(cx, &state, &answer, out);
        } else {
            self.stamp_moving(cx, &state, out);
        }
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        match name {
            "area" => self.area = above_zero(&self.name, name, value)?,
            "w" => self.width = above_zero(&self.name, name, value)?,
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
        let mut list = vec![Tunable::new("area", self.area), Tunable::new("w", self.width)];
        list.extend(multiplier(self.multiplier));
        list.push(Tunable::new("temp", self.temperature.kelvin() - CELSIUS));
        list
    }

    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        match name {
            "area" => return Some(self.area),
            "w" => return Some(self.width),
            "m" => return Some(self.multiplier),
            "temp" => return Some(self.temperature.kelvin() - CELSIUS),
            _ => {}
        }
        let quantity = self.kind.quantity(name)?;
        let volts = self.relative(self.volts(cx));
        if let Quantity::Voltage(plus, minus) = quantity {
            return Some(volts[plus] - volts[minus]);
        }
        // Results have no unknowns of the inner nodes. At rest they follow from the voltages,
        // but during a transient analysis they depend on the past.
        if cx.transient {
            return None;
        }
        let mut system = self.statics.system();
        let iterations = self.section.common.iterations;
        let limits = Limits { iterations, currents: [f64::INFINITY; MOST_CONTACTS] };
        let start = self.statics.unbiased();
        let (state, end) = self.statics.approach(&mut system, start, volts, limits);
        let value =
            (end == End::Wanted).then(|| self.quantity(quantity, &state, &mut system)).flatten();
        Some(value.unwrap_or(f64::NAN))
    }
}
