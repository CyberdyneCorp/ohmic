//! One transistor on an insulator in a circuit.
//!
//! How the parts add up at the nodes is derived from `b4soild.c` of BSIMSOI 4.4
//! of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use std::sync::Arc;

use ohmic_base::{SimResult, StateSlot, Unknown};
use ohmic_device::{
    ChargeSlot, DeviceModel, ElementSpec, EvalContext, Layout, NoiseSource, Options, Record, Sink,
    Stamps, Tunable,
};
use ohmic_models::kit::{BOLTZMANN, Bias, Controls, Dual, NoiseList, Written, report, same_nodes};
use ohmic_models::limit;

use super::instance::Instance;
use super::law::{Evaluation, Law, Point, Query};
use super::nodes::{Nodes, Shape};
use super::wiring::{Wiring, core_pairs, junction_pairs};
use crate::common::{Adjustable, Alike, Notes};

/// Positions of the voltages among the controls.
const GATE: usize = 0;
const DRAIN: usize = 1;
const BODY: usize = 2;
const SUBSTRATE: usize = 3;
const HEAT: usize = 4;

/// Largest steps of the voltage of the body in forward bias, of that of the
/// substrate, and of the temperature.
const BODY_STEP: f64 = 0.2;
const SUBSTRATE_STEP: f64 = 3.0;
const HEAT_STEP: f64 = 5.0;

/// Share of `gmin` that lies between body and source.
const LEAK: f64 = 1e-6;

/// A transistor with the model `L`.
#[derive(Clone, Debug)]
pub(super) struct Transistor<L: Law> {
    name: String,
    card: Written<L::Card>,
    /// Shared with transistors that are equal, as the law is.
    instance: Arc<Instance>,
    nodes: Nodes,
    controls: Controls<5>,
    /// The voltages of the junctions where the body has a resistance.
    junctions: Option<Controls<2>>,
    threshold: StateSlot,
    stored: [ChargeSlot; 4],
    stored_at_ends: [ChargeSlot; 2],
    wiring: Wiring,
    law: Arc<L>,
}

/// Where the transistor is evaluated: at the channel and at the junctions.
struct Where {
    core: Bias<5>,
    ends: Bias<3>,
}

/// Slopes by the voltages from the acting source as those by the voltages from
/// the source.
fn turned(is_reversed: bool, flow: Dual<5>) -> Dual<5> {
    if !is_reversed {
        return flow;
    }
    let [gate, drain, body, substrate, heat] = flow.slope;
    let slope = [gate, -(gate + drain + body + substrate), body, substrate, heat];
    Dual { value: flow.value, slope }
}

/// The same for those by the voltages of the junctions.
fn turned_ends(is_reversed: bool, flow: Dual<3>) -> Dual<3> {
    if !is_reversed {
        return flow;
    }
    let [source, drain, heat] = flow.slope;
    Dual { value: flow.value, slope: [drain, source, heat] }
}

/// The same for one that depends on the voltage of the contact of the body too.
fn turned_contact(is_reversed: bool, flow: Dual<6>) -> Dual<6> {
    if !is_reversed {
        return flow;
    }
    let [gate, drain, body, substrate, heat, contact] = flow.slope;
    let by_drain = -(gate + drain + body + substrate + contact);
    Dual { value: flow.value, slope: [gate, by_drain, body, substrate, heat, contact] }
}

/// Moves by at most `step`.
fn within(new: f64, old: f64, step: f64) -> f64 {
    new.clamp(old - step, old + step)
}

/// Limits a voltage from the body to an end.
fn forward(new: f64, old: f64) -> f64 {
    new.clamp(old.min(0.0) * 2.0 - 1.0, old.max(0.0) + BODY_STEP)
}

/// `value`, or `new` when both only differ by rounding. `value` is a sum with
/// `part`, which can be far larger than `new`.
fn unless_rounded(value: f64, new: f64, part: f64) -> f64 {
    if (value - new).abs() <= 1e-12 * new.abs().max(part.abs()) { new } else { value }
}

/// Limits all voltages of the channel.
fn limited(new: [f64; 5], old: [f64; 5], threshold: f64) -> [f64; 5] {
    let [gate, drain] = limit::channel([new[GATE], new[DRAIN]], [old[GATE], old[DRAIN]], threshold);
    let body = if drain >= 0.0 {
        forward(new[BODY], old[BODY])
    } else {
        let to_drain = new[BODY] - drain;
        unless_rounded(forward(to_drain, old[BODY] - old[DRAIN]) + drain, new[BODY], drain)
    };
    [
        gate,
        drain,
        body,
        within(new[SUBSTRATE], old[SUBSTRATE], SUBSTRATE_STEP),
        within(new[HEAT], old[HEAT], HEAT_STEP),
    ]
}

impl<L: Law> Transistor<L> {
    pub(super) fn new(
        spec: &ElementSpec,
        card: Written<L::Card>,
        options: &Options,
        layout: &mut dyn Layout,
        (alike, notes): (&mut Alike<Instance, L>, &mut Notes),
    ) -> SimResult<Self> {
        let mut instance = Instance::read(spec)?;
        instance.temperature.update(&spec.name, options)?;
        if instance.debugs {
            let message = "`debug` adds no nodes here: the netlist can ask for inner quantities \
                           by their names, such as `@m1[gm]`";
            notes.add("debug", message.to_string());
        }
        if instance.start.has_contact() {
            let message = "`icvps` has no effect: `icvbs` is the initial voltage of the body";
            notes.add("icvps", message.to_owned());
        }
        let size = [instance.channel.length, instance.channel.width];
        let make =
            |instance: &Instance, notes: &mut Notes| L::new(&spec.name, &card, instance, notes);
        let (instance, law) = alike.get(&*card, size, instance, notes, make)?;
        let nodes = Nodes::new(layout, spec, law.shape())?;
        let polarity = L::polarity(&card);
        let pairs = core_pairs(&nodes);
        let ends = junction_pairs(&nodes);
        let junctions =
            (law.shape().body).then(|| Controls::new(layout, [ends[0], ends[1]], polarity));
        Ok(Self {
            name: spec.name.clone(),
            controls: Controls::new(layout, pairs, polarity),
            junctions,
            threshold: layout.state(),
            stored: std::array::from_fn(|_| layout.charge(&pairs)),
            stored_at_ends: std::array::from_fn(|_| layout.charge(&ends)),
            wiring: Wiring::new(layout, &nodes, law.shape()),
            card,
            instance,
            nodes,
            law,
        })
    }

    /// The nodes, for a comparison after a change.
    fn shape(&self) -> Shape {
        self.law.shape()
    }

    fn refresh(&mut self) -> SimResult<()> {
        let law = L::new(&self.name, &self.card, &self.instance, &mut Notes::default())?;
        self.law = Arc::new(law);
        Ok(())
    }

    /// The point at voltages from the source.
    fn point(&self, core: [f64; 5], ends: [f64; 3], contact: Option<f64>, stores: bool) -> Point {
        let [gate, drain, body, substrate, heat] = core;
        let polarity = self.controls.polarity;
        let is_reversed = drain < 0.0;
        let [source_end, drain_end, _] = ends;
        let (volts, junctions) = if is_reversed {
            ([gate - drain, -drain, body - drain, substrate - drain], [drain_end, source_end])
        } else {
            ([gate, drain, body, substrate], [source_end, drain_end])
        };
        let contact_voltage = contact.map(|volts| volts - drain.min(0.0));
        Point {
            volts,
            junctions,
            rise: polarity * heat,
            polarity,
            is_reversed,
            contact: self.nodes.contacted,
            contact_voltage,
            stores,
        }
    }

    /// Of the contact of the body above the source, where the current to it
    /// depends on the bias.
    fn contact_voltage(&self, cx: &EvalContext<'_>) -> Option<f64> {
        let (ends, _) = self.wiring.biased_contact.as_ref()?;
        Some(self.controls.polarity * cx.across(ends[1], self.nodes.source[1]))
    }

    /// The voltages of the junctions where they are those of the channel.
    fn ends_of(core: [f64; 5]) -> [f64; 3] {
        [core[BODY], core[BODY] - core[DRAIN], core[HEAT]]
    }

    fn bias(&self, cx: &EvalContext<'_>, out: &mut impl Sink) -> Where {
        let (start, polarity) = (&self.instance.start, self.controls.polarity);
        let [gate, drain, body, substrate] = start.first(polarity, self.law.threshold(&self.card));
        let core = self.controls.bias(
            cx,
            out,
            [gate, drain, body, substrate, 0.0],
            |new| {
                let [gate, drain, body, substrate, heat] = new;
                let [gate, drain, body, substrate] =
                    start.over(polarity, [gate, drain, body, substrate]);
                [gate, drain, body, substrate, heat]
            },
            |new, old| limited(new, old, cx.state[self.threshold.index()]),
        );
        let Some(junctions) = &self.junctions else {
            let ends = Bias { at: Self::ends_of(core.at), offset: Self::ends_of(core.offset) };
            return Where { core, ends };
        };
        let ends = junctions.bias(
            cx,
            out,
            [body, body - drain],
            |new| new,
            |new, old| [forward(new[0], old[0]), forward(new[1], old[1])],
        );
        let with_heat = |[a, b]: [f64; 2], heat| [a, b, heat];
        let ends = Bias {
            at: with_heat(ends.at, core.at[HEAT]),
            offset: with_heat(ends.offset, core.offset[HEAT]),
        };
        Where { core, ends }
    }

    /// What the solver has, for results.
    fn solved(&self, cx: &EvalContext<'_>) -> ([f64; 5], Point) {
        let at = self.controls.voltages(cx);
        let ends = match &self.junctions {
            Some(junctions) => {
                let [source, drain] = junctions.voltages(cx);
                [source, drain, at[HEAT]]
            }
            None => Self::ends_of(at),
        };
        (at, self.point(at, ends, self.contact_voltage(cx), true))
    }

    /// Adds the currents that depend on the bias.
    fn currents(&self, out: &mut impl Sink, at: &Where, flows: &Evaluation, gmin: f64) {
        let (is_reversed, m) = (at.core.at[DRAIN] < 0.0, self.instance.channel.multiplier);
        let polarity = self.controls.polarity;
        let turn = |flow: Dual<5>| turned(is_reversed, flow) * m;
        let [current, impact] = [flows.current, flows.impact].map(turn);
        let [from_source, from_drain] = flows.surface.map(turn);
        let [to_source, to_drain, to_body] = flows.tunnelling.map(turn);
        let mut leak = Dual::constant(at.core.at[BODY] * gmin * LEAK * m);
        leak.slope[BODY] = gmin * LEAK * m;
        let drain = current + impact + from_drain - to_drain;
        let source = -current + from_source - to_source;
        let gate = to_source + to_drain + to_body;
        let body = -(impact + from_source + from_drain + to_body);
        let (drain, source) = if is_reversed { (source, drain) } else { (drain, source) };
        let none = Dual::constant(0.0);
        let rows = [gate, drain, source - leak, body + leak, none];
        self.wiring.core.currents(out, polarity, &at.core.offset, &rows);

        let turn = |flow: Dual<3>| turned_ends(is_reversed, flow) * m;
        let [bipolar, impact] = [flows.bipolar, flows.impact_by_bipolar].map(turn);
        let [at_source, at_drain] = flows.junctions.map(turn);
        let drain = bipolar + impact - at_drain;
        let source = -bipolar - at_source;
        let rows = if is_reversed {
            [source, drain, at_drain, at_source, -impact]
        } else {
            [drain, source, at_source, at_drain, -impact]
        };
        self.wiring.ends.currents(out, polarity, &at.ends.offset, &rows);
        if let (Some((_, flow)), Some(current)) = (&self.wiring.biased_contact, flows.contact) {
            let [a, b, c, d, e] = at.core.offset;
            // The voltage of the contact is always that of the solver.
            let current = turned_contact(is_reversed, current) * m;
            flow.current(out, polarity, current.linearised(&[a, b, c, d, e, 0.0]));
        }
        if let Some(heat) = &self.wiring.heat {
            // The control of the temperature has the polarity as a factor too.
            let power = turned(is_reversed, flows.power) * (-m * polarity);
            heat.power.currents(out, polarity, &at.core.offset, &[power]);
        }
    }

    /// Adds the charges that depend on the bias.
    fn charges(&self, out: &mut impl Sink, at: &Where, flows: &Evaluation) {
        let Some(stored) = &flows.charges else { return };
        let (is_reversed, m) = (at.core.at[DRAIN] < 0.0, self.instance.channel.multiplier);
        let polarity = self.controls.polarity;
        let [gate, drain, body, substrate] =
            stored.nodes.map(|charge| turned(is_reversed, charge) * m);
        let source = -(gate + drain + body + substrate);
        let (drain, source) = if is_reversed { (source, drain) } else { (drain, source) };
        let rows = [gate, drain, source, body, substrate];
        self.wiring.core.charges(out, polarity, &at.core.offset, &rows);
        report(out, polarity, &self.stored, &[gate, drain, body, substrate]);
        let [mut source, mut drain] =
            stored.junctions.map(|charge| turned_ends(is_reversed, charge) * m);
        if is_reversed {
            std::mem::swap(&mut source, &mut drain);
        }
        let rows = [-drain, -source, source, drain, Dual::constant(0.0)];
        self.wiring.ends.charges(out, polarity, &at.ends.offset, &rows);
        report(out, polarity, &self.stored_at_ends, &[source, drain]);
    }

    /// Adds the charges that one voltage controls each.
    fn plain_charges(&self, cx: &EvalContext<'_>, out: &mut impl Sink, at: &Where) {
        let (polarity, m) = (self.controls.polarity, self.instance.channel.multiplier);
        let [gate, drain, _, substrate, _] = at.core.at;
        // Given initial voltages count for the terminals as well.
        let volts = |ends: [Unknown; 2], given: f64| {
            let volts = if cx.from_initial_conditions && self.shape().gate != 3 {
                given
            } else {
                polarity * cx.across(ends[0], ends[1])
            };
            Dual::variables([volts])[0]
        };
        let [to_source, to_drain, to_substrate] = &self.wiring.overlaps;
        for (end, ((ends, flow), given)) in
            [(to_source, gate), (to_drain, gate - drain)].into_iter().enumerate()
        {
            flow.charge(out, polarity, self.law.overlap(end, volts(*ends, given)) * m);
        }
        let farads = self.law.overlap_of_substrate(&self.card);
        let (ends, flow) = to_substrate;
        flow.charge(out, polarity, volts(*ends, gate - substrate) * (farads * m));
        let below = [-substrate, drain - substrate];
        for (end, ((ends, flow), given)) in self.wiring.back.iter().zip(below).enumerate() {
            let charge = self.law.back(&self.card, end, volts(*ends, given));
            flow.charge(out, polarity, charge * m);
        }
    }

    /// Adds the resistances and what crosses them.
    fn resistances(
        &self,
        cx: &EvalContext<'_>,
        out: &mut impl Sink,
        at: &Where,
        details: &L::Details,
    ) {
        let (polarity, m) = (self.controls.polarity, self.instance.channel.multiplier);
        let is_reversed = at.core.at[DRAIN] < 0.0;
        let rise = polarity * at.core.at[HEAT];
        for (end, lead) in self.wiring.leads.iter().enumerate() {
            let Some(lead) = lead else { continue };
            let controls = lead.controls(cx, polarity);
            let siemens = self.law.series(&self.card, end, controls, Some(rise));
            lead.stamp(cx, out, polarity, siemens * m);
        }
        if let Some(electrode) = &self.wiring.gate.electrode {
            electrode.stamp(cx, out, self.law.gate() * m);
        }
        if let Some((ends, flow)) = &self.wiring.gate.channel {
            let siemens = turned(is_reversed, self.law.gate_channel(details)) * m;
            let across = polarity * cx.across(ends[0], ends[1]);
            let [a, b, c, d, e] = siemens.slope.map(|slope| slope * across);
            // At the voltages of the solver.
            let value = siemens.linearised(&at.core.offset).value;
            let slope = [a, b, c, d, e, siemens.value];
            flow.current(out, polarity, Dual { value: value * across, slope });
        }
        let (contact, bodies) = self.law.body();
        if let Some(conductance) = &self.wiring.contact {
            conductance.stamp(cx, out, contact * m);
        }
        if let Some((ends, flow)) = &self.wiring.through_contact {
            let volts = [polarity * cx.across(ends[0], ends[1]), at.core.at[HEAT]];
            let [volts, _] = Dual::variables(volts);
            flow.current(
                out,
                polarity,
                self.law.through_contact(&self.card, volts, Some(rise)) * m,
            );
        }
        if let Some(ends) = &self.wiring.bodies {
            for (conductance, siemens) in ends.iter().zip(bodies) {
                conductance.stamp(cx, out, siemens * m);
            }
        }
        if let Some(heat) = &self.wiring.heat {
            let [resistance, capacitance] = self.law.heat();
            heat.resistance.stamp(cx, out, m / resistance);
            if !cx.at_rest {
                let [rise] = Dual::variables([cx.at(self.nodes.temperature)]);
                heat.capacitance.charge(out, 1.0, rise * (capacitance * m));
            }
        }
    }
}

impl<L: Law> Transistor<L> {
    /// Evaluates the equations.
    fn contribute(&self, cx: &EvalContext<'_>, out: &mut impl Sink) {
        let at = self.bias(cx, out);
        let point = self.point(at.core.at, at.ends.at, self.contact_voltage(cx), !cx.at_rest);
        let (flows, details) = self.law.evaluate(&self.card, &point);
        out.save(self.threshold, flows.threshold);
        self.currents(out, &at, &flows, cx.gmin);
        self.resistances(cx, out, &at, &details);
        if !cx.at_rest {
            self.charges(out, &at, &flows);
            self.plain_charges(cx, out, &at);
        }
    }
}

impl<L: Law> DeviceModel for Transistor<L> {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        let mut instance = *self.instance;
        instance.temperature.update(&self.name, options)?;
        if instance == *self.instance {
            return Ok(());
        }
        self.instance = Arc::new(instance);
        self.refresh()
    }

    fn is_slow(&self) -> bool {
        true
    }

    fn can_rest(&self) -> bool {
        true
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        self.contribute(cx, out);
    }

    fn record(&self, cx: &EvalContext<'_>, record: &mut Record) {
        self.contribute(cx, record);
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        let (at, point) = self.solved(cx);
        let (flows, details) = self.law.evaluate(&self.card, &point);
        let noise = self.law.noise(&self.card, &details, &flows, point.rise);
        let m = self.instance.channel.multiplier;
        let thermal = m * 4.0 * BOLTZMANN * (self.instance.temperature.kelvin() + point.rise);
        let polarity = self.controls.polarity;
        let mut list = NoiseList::new(&self.name, out);
        for (end, mechanism) in [(1, "thermal_rd"), (0, "thermal_rs")] {
            let Some(lead) = &self.wiring.leads[end] else { continue };
            let controls = lead.controls(cx, polarity);
            let siemens = self.law.series(&self.card, end, controls, Some(point.rise)).value;
            let is_source = (end == 0) != point.is_reversed;
            let by_source = if is_source { noise.by_source * siemens } else { 0.0 };
            list.white(mechanism, lead.ends, thermal * siemens * (1.0 + by_source));
        }
        self.gate_noise(&mut list, thermal, &details);
        let (contact, bodies) = self.law.body();
        if let Some(conductance) = self.wiring.contact.as_ref().filter(|_| noise.more) {
            list.white("thermal_rbody", conductance.ends(), thermal * contact);
        }
        if let Some(ends) = &self.wiring.bodies {
            let names = ["thermal_rbsb", "thermal_rbdb"];
            for ((conductance, siemens), mechanism) in ends.iter().zip(bodies).zip(names) {
                list.white(mechanism, conductance.ends(), thermal * siemens);
            }
        }
        let ends = [self.nodes.drain[1], self.nodes.source[1]];
        list.white("thermal_channel", ends, thermal * noise.thermal);
        list.flicker(ends, at[DRAIN], m * noise.flicker, noise.exponent);
        let tunnelling = if noise.more { m } else { 0.0 };
        let [to_source, to_drain, to_body] = flows.tunnelling.map(|flow| tunnelling * flow.value);
        let [at_source, at_drain] =
            [0, 1].map(|end: usize| m * noise.junctions[end] * flows.junctions[end].value);
        let [drain, source] = if point.is_reversed { [ends[1], ends[0]] } else { ends };
        let (gate, body) = (self.nodes.gate[2], self.nodes.body);
        list.shot("shot_igs", [gate, source], to_source);
        list.shot("shot_igd", [gate, drain], to_drain);
        list.shot("shot_igb", [gate, body], to_body);
        list.shot("shot_ibs", [body, source], at_source);
        list.shot("shot_ibd", [body, drain], at_drain);
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let mut next = self.clone();
        if !Arc::make_mut(&mut next.instance).set(&self.name, name, value)?
            && !next.card.change(name, value, |card| L::read(&self.name, card))?
        {
            return Ok(false);
        }
        next.instance.channel.check_bin(&self.name, self.card.card(), next.instance.fingers)?;
        next.refresh()?;
        same_nodes(&self.name, name, self.shape() == next.shape())?;
        *self = next;
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        let mut list = self.instance.tunables(&["sa", "sb", "sd", "rth0", "cth0"]);
        list.extend(self.card.tunables());
        list
    }

    /// Voltages, currents and charges have the sign of an n-channel device, and
    /// what belongs to the channel is seen from the end that acts as the source.
    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let ([vgs, vds, vbs, ves, _], point) = self.solved(cx);
        match name {
            "vgs" => return Some(vgs),
            "vds" => return Some(vds),
            "vbs" => return Some(vbs),
            "vbd" => return Some(vbs - vds),
            "ves" => return Some(ves),
            "deltemp" => return Some(point.rise),
            _ => {}
        }
        if let Some(value) = self.instance.get(name) {
            return Some(value);
        }
        let (flows, details) = self.law.evaluate(&self.card, &point);
        match name {
            "vth" | "von" => return Some(flows.threshold),
            "vdsat" => return Some(self.law.query(&details, Query::Saturation)),
            _ => {}
        }
        flows
            .of_channel(name)
            .or_else(|| flows.of_ends(name, point.is_reversed))
            .map(|value| value * self.instance.channel.multiplier)
    }
}

impl<L: Law> Transistor<L> {
    fn gate_noise(&self, list: &mut NoiseList<'_>, thermal: f64, details: &L::Details) {
        let gate = &self.wiring.gate;
        if let Some(electrode) = &gate.electrode {
            list.white("thermal_rg", electrode.ends(), thermal * self.law.gate());
        } else if let Some((ends, _)) = &gate.channel {
            // Only the resistance of the electrode makes noise, seen through both.
            let (whole, own) = (self.law.gate_channel(details).value, self.law.gate());
            let share = whole / own;
            list.white("thermal_rg", *ends, thermal * own * share * share);
        }
    }
}

impl Evaluation {
    /// Currents and conductances of the channel in amperes and siemens.
    fn of_channel(&self, name: &str) -> Option<f64> {
        let [gm, gds, gmbs, gme, _] = self.current.slope;
        let [by_source, by_drain, _] = self.bipolar.slope;
        let [to_source, to_drain, to_body] = self.tunnelling;
        Some(match name {
            "id" | "ids" | "cd" => self.current.value + self.bipolar.value,
            "ic" => self.bipolar.value,
            "isub" | "iii" => self.impact.value,
            "igisl" => self.surface[0].value,
            "igidl" => self.surface[1].value,
            "igs" => to_source.value,
            "igd" => to_drain.value,
            "igb" => to_body.value,
            "gm" => gm,
            "gds" => gds - by_drain,
            "gmb" | "gmbs" => gmbs + by_source + by_drain,
            "gme" => gme,
            _ => return self.of_nodes(name),
        })
    }

    /// Charges in coulombs and capacitances in farads of the channel.
    fn of_nodes(&self, name: &str) -> Option<f64> {
        let [gate, drain, body, substrate] = self.charges.as_ref()?.nodes;
        let source = -(gate + drain + body + substrate);
        let node = |letter: char| match letter {
            'g' => Some((gate, GATE)),
            'd' => Some((drain, DRAIN)),
            'b' => Some((body, BODY)),
            'e' => Some((substrate, SUBSTRATE)),
            's' => Some((source, HEAT)),
            _ => None,
        };
        let letters: Vec<char> = name.chars().collect();
        match letters[..] {
            ['q', of] => node(of).map(|(charge, _)| charge.value),
            ['c', of, by] => {
                let ((charge, _), (_, by)) = (node(of)?, node(by)?);
                let by_source = -charge.slope[..HEAT].iter().sum::<f64>();
                Some(if by == HEAT { by_source } else { charge.slope[by] })
            }
            _ => None,
        }
    }

    /// Currents and capacitances of the junctions at the real source and drain.
    fn of_ends(&self, name: &str, is_reversed: bool) -> Option<f64> {
        let [source, drain] = if is_reversed { [1, 0] } else { [0, 1] };
        let junctions = self.charges.as_ref().map(|charges| charges.junctions);
        Some(match name {
            "ibs" => self.junctions[source].value,
            "ibd" => self.junctions[drain].value,
            "gbs" => self.junctions[source].slope[source],
            "gbd" => self.junctions[drain].slope[drain],
            "capbs" => junctions?[source].slope[source],
            "capbd" => junctions?[drain].slope[drain],
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::transistors;
    use crate::soi::Builder;
    use crate::version::Soi;

    #[test]
    fn equal_transistors_share_their_laws() {
        let (mut layout, specs) = transistors(58.0);
        let (mut builder, options) = (Builder::default(), Options::default());
        for spec in &specs {
            builder.add(spec, Soi::V4, &options, &mut layout, &mut Vec::new()).unwrap();
        }
        let mut all = builder.v4.transistors;
        for one in &mut all {
            // As a batch does, which knows the temperature last.
            one.set_temperature(&options).unwrap();
        }
        let is_same = |a: usize, b: usize| Arc::ptr_eq(&all[a].law, &all[b].law);
        assert_eq!([is_same(0, 1), is_same(0, 2)], [true, false]);
        assert!(all[0].set_parameter("w", 3e-6).unwrap());
        assert_eq!([all[0].instance.channel.width, all[1].instance.channel.width], [3e-6, 1e-6]);
        // Kilobytes if every transistor has laws of its own.
        assert!(size_of::<Transistor<crate::soi::v4::Model>>() <= 1800);
    }
}
