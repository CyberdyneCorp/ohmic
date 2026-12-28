//! `D` with a model of the type `numd`: two contacts at the ends of a row of nodes.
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

use crate::description::Description;
use crate::solve::{Bias, Limits};
use crate::structure::{ELECTRONS, HOLES, POTENTIAL, Point, Structure, Total};

/// Zero degrees Celsius in kelvin.
const CELSIUS: f64 = 273.15;
/// Below zero, a concentration is only a rounding error up to this size.
const ROUNDING: f64 = 1e-12;
/// A current that is never too much for one iteration, in A/cm2.
const FREE_CURRENT: f64 = 1.0;

/// How far the voltage may be from the one that belongs to a current, in volts.
const CLOSE_VOLTAGE: f64 = 1e-7;

/// The matrix entries of the equations of one node: by neighbour, equation and unknown.
type Slots = [[[MatrixSlot; 3]; 3]; 3];

/// Where the current of the terminals goes.
#[derive(Clone, Debug)]
struct Probe {
    /// The edge of the mesh whose current it is.
    edge: usize,
    /// For each terminal the entries by the unknowns of the two nodes.
    slots: [[[MatrixSlot; 3]; 2]; 2],
}

/// The equations at one temperature.
#[derive(Debug)]
struct State {
    structure: Structure,
    equilibrium: Vec<Point>,
}

/// A device in one dimension with two contacts.
#[derive(Clone, Debug)]
pub(crate) struct Numd {
    name: String,
    description: Arc<Description>,
    area: f64,
    multiplier: f64,
    temperature: InstanceTemperature,
    state: Arc<State>,
    ends: [Unknown; 2],
    inner: Vec<[Unknown; 3]>,
    slots: Vec<Slots>,
    probe: Probe,
    /// The electrons and holes that came since equilibrium.
    stored: [ChargeSlot; 2],
    /// The last static solution: voltage, current and conductance per cm2.
    last: [StateSlot; 3],
}

/// Where the equations are evaluated.
struct Place {
    points: Vec<Point>,
    /// From there to the present unknowns.
    offsets: Vec<Point>,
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

impl Numd {
    pub(crate) fn new(
        spec: &ElementSpec,
        description: Arc<Description>,
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let ends: [Unknown; 2] = terminals(spec)?;
        let mut reader = Reader::instance(spec);
        let area = reader.positive(&["area"], 1.0)?;
        let multiplier = reader.positive(&["m"], 1.0)?;
        reader.flag("off")?;
        let mut temperature = InstanceTemperature::read(&mut reader)?;
        reader.finish(&["ic", "pj", "w", "l"])?;
        temperature.update(&spec.name, options)?;
        let state = State::new(&spec.name, &description, &temperature)?;
        let count = state.structure.len() - 2;
        let unknown = |layout: &mut dyn Layout, kind: &str, at: usize| {
            layout.branch(&format!("{}#{kind}{at}", spec.name))
        };
        let inner: Vec<[Unknown; 3]> =
            (1..=count).map(|at| ["psi", "n", "p"].map(|kind| unknown(layout, kind, at))).collect();
        let slots = (0..count)
            .map(|at| node_slots(layout, ends, &inner, at, description.effects.avalanche))
            .collect();
        let edge = state.structure.emptiest_edge(&state.equilibrium);
        let probe = Probe::new(layout, ends, &inner, edge);
        let stored = [ELECTRONS, HOLES].map(|carrier| {
            let controls: Vec<_> =
                inner.iter().map(|node| [node[carrier], Unknown::GROUND]).collect();
            layout.charge(&controls)
        });
        Ok(Self {
            name: spec.name.clone(),
            description,
            area,
            multiplier,
            temperature,
            state: Arc::new(state),
            ends,
            inner,
            slots,
            probe,
            stored,
            last: std::array::from_fn(|_| layout.state()),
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

    /// All nodes at the present unknowns.
    fn present(&self, cx: &EvalContext<'_>) -> Vec<Point> {
        let mut points = Vec::with_capacity(self.inner.len() + 2);
        let contact = |end: usize| {
            let known = self.state.equilibrium[end * (self.inner.len() + 1)];
            [known[POTENTIAL] + cx.at(self.ends[end]), known[ELECTRONS], known[HOLES]]
        };
        points.push(contact(0));
        points.extend(self.inner.iter().map(|node| node.map(|unknown| cx.at(unknown))));
        points.push(contact(1));
        points
    }

    /// The static solution at the present voltages, or at the closest ones that were found
    /// and do not need far more current than the last solution makes one expect.
    fn at_rest(&self, cx: &EvalContext<'_>, present: &[Point]) -> (Vec<Point>, bool) {
        let State { structure, equilibrium } = &*self.state;
        let limit = self.description.iterations;
        let voltage = cx.across(self.ends[0], self.ends[1]);
        let most = if cx.first_iteration || cx.from_initial_conditions {
            f64::INFINITY
        } else {
            let [last, current, slope]: [f64; 3] = self.last.map(|slot| cx.state[slot.index()]);
            (2.0 * (current + slope * (voltage - last)).abs()).max(FREE_CURRENT)
        };
        let limits = Limits { iterations: limit, current: most, edge: self.probe.edge };
        let is_wanted =
            |points: &[Point]| structure.total(self.probe.edge, points).current.abs() <= most;
        let is_guess = |point: &Point| point[ELECTRONS] > 0.0 && point[HOLES] > 0.0;
        if !cx.first_iteration && present.iter().all(is_guess) {
            let mut points = present.to_vec();
            if structure.settle(&mut points, limit) && is_wanted(&points) {
                return (points, false);
            }
            // At a breakdown the circuit decides about the current, not about the voltage.
            let guess = Bias { points: present.to_vec(), voltage };
            let current = structure.total(self.probe.edge, present).current;
            if current.abs() > FREE_CURRENT
                && current.abs() <= most
                && let Some(found) = structure.at_current(&guess, current, limits)
            {
                return (found.points, (found.voltage - voltage).abs() > CLOSE_VOLTAGE);
            }
        }
        let mut bias = structure.bias(equilibrium, voltage, limits);
        let common = cx.at(self.ends[1]);
        bias.points.iter_mut().for_each(|point| point[POTENTIAL] += common);
        (bias.points, bias.voltage != voltage)
    }

    /// Keeps what [`at_rest`](Self::at_rest) needs next time. Per cm2.
    fn remember(&self, points: &[Point], out: &mut Stamps<'_>) {
        let structure = &self.state.structure;
        let voltage =
            |node: usize| points[node][POTENTIAL] - self.state.equilibrium[node][POTENTIAL];
        let current = structure.total(self.probe.edge, points).current;
        let slope = self.admittance(points).map_or(0.0, |[conductance, _]| conductance);
        let values = [voltage(0) - voltage(points.len() - 1), current, slope / self.section()];
        for (slot, value) in self.last.into_iter().zip(values) {
            out.save(slot, value);
        }
    }

    /// Chooses where to evaluate.
    fn place(&self, cx: &EvalContext<'_>) -> Place {
        let present = self.present(cx);
        let (points, is_limited) = if cx.at_rest || cx.first_iteration || cx.from_initial_conditions
        {
            self.at_rest(cx, &present)
        } else {
            let mut points = present.clone();
            let mut is_limited = false;
            for value in points.iter_mut().flat_map(|point| &mut point[ELECTRONS..]) {
                is_limited |= *value < -ROUNDING;
                *value = value.max(0.0);
            }
            (points, is_limited)
        };
        let offset = |(present, point): (&Point, &Point)| {
            if cx.from_initial_conditions {
                return [0.0; 3];
            }
            std::array::from_fn(|unknown| present[unknown] - point[unknown])
        };
        let offsets = present.iter().zip(&points).map(offset).collect();
        Place { points, offsets, is_limited }
    }

    /// Adds the equations of the inner nodes without their charges.
    fn stamp_rows(&self, place: &Place, out: &mut Stamps<'_>) {
        let section = self.section();
        let factors = [1.0, section, section];
        let rows = self.state.structure.rows(&place.points);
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
                let present = place.points[at][carrier] + place.offsets[at][carrier];
                out.add_q(node[carrier], unit * present);
                out.add_c(self.slots[at - 1][1][carrier][carrier], unit);
                sum += unit * (present - equilibrium[at][carrier]);
                slopes.push(unit);
            }
            out.store(stored, sum, &slopes);
        }
    }

    /// Adds the current of the terminals.
    fn stamp_terminals(&self, place: &Place, out: &mut Stamps<'_>) {
        let Probe { edge, slots } = &self.probe;
        let section = self.section();
        let total = self.state.structure.total(*edge, &place.points);
        let offsets = &place.offsets[*edge..edge + 2];
        let mut current = total.current;
        let mut charge = total.charge;
        for (offset, slopes) in offsets.iter().zip(&total.current_by) {
            current += dot(slopes, offset);
        }
        charge += total.charge_slope * (offsets[0][POTENTIAL] - offsets[1][POTENTIAL]);
        for (end, sign) in [(0, section), (1, -section)] {
            out.add_f(self.ends[end], sign * current);
            out.add_q(self.ends[end], sign * charge);
            for (side, slopes) in total.current_by.iter().enumerate() {
                for (slot, slope) in slots[end][side].iter().zip(slopes) {
                    out.add_g(*slot, sign * slope);
                }
                let sign = if side == 0 { sign } else { -sign };
                out.add_c(slots[end][side][POTENTIAL], sign * total.charge_slope);
            }
        }
    }

    /// Conductance in siemens and capacitance in farads between the terminals.
    fn admittance(&self, points: &[Point]) -> Option<[f64; 2]> {
        let edge = self.probe.edge;
        let structure = &self.state.structure;
        let [still, moving] = structure.response(points)?;
        let Total { current_by, charge_slope, .. } = structure.total(edge, points);
        let through = |response: &[Point]| {
            dot(&current_by[0], &response[edge]) + dot(&current_by[1], &response[edge + 1])
        };
        let across = still[edge][POTENTIAL] - still[edge + 1][POTENTIAL];
        Some(
            [through(&still), through(&moving) + charge_slope * across]
                .map(|value| value * self.section()),
        )
    }
}

fn dot(a: &Point, b: &Point) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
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
        Self { edge, slots }
    }
}

impl DeviceModel for Numd {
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
            self.remember(&place.points, out);
        }
        self.stamp_rows(&place, out);
        self.stamp_terminals(&place, out);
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
        match name {
            "area" => return Some(self.area),
            "m" => return Some(self.multiplier),
            "temp" => return Some(self.temperature.kelvin() - CELSIUS),
            "vd" => return Some(cx.across(self.ends[0], self.ends[1])),
            _ => {}
        }
        // Results have no unknowns of the inner nodes. At rest they follow from the voltage,
        // but during a transient analysis they depend on the past.
        if cx.transient {
            return None;
        }
        let State { structure, equilibrium } = &*self.state;
        let voltage = cx.across(self.ends[0], self.ends[1]);
        let iterations = self.description.iterations;
        let limits = Limits { iterations, current: f64::INFINITY, edge: self.probe.edge };
        let bias = structure.bias(equilibrium, voltage, limits);
        if bias.voltage != voltage {
            return Some(f64::NAN);
        }
        let current = || self.section() * structure.total(self.probe.edge, &bias.points).current;
        let admittance =
            |part: usize, sign: f64| self.admittance(&bias.points).map(|parts| sign * parts[part]);
        match name {
            "id" | "i" | "c" => Some(current()),
            "p" => Some(current() * voltage),
            "gd" | "g11" | "g22" => admittance(0, 1.0),
            "g12" | "g21" => admittance(0, -1.0),
            "cd" | "c11" | "c22" => admittance(1, 1.0),
            "c12" | "c21" => admittance(1, -1.0),
            _ => None,
        }
    }
}
