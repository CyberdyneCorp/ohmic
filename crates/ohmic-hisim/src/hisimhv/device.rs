//! One transistor in a circuit.
//!
//! How the parts add up at the nodes is derived from `hsmhv2ld.c` and
//! `hsmhv2noi.c` of HiSIM_HV 2.2.0 of Hiroshima University and STARC, and
//! changed; see `NOTICE.md`.

use ohmic_base::{SimResult, StateSlot};
use ohmic_device::{
    ChargeSlot, DeviceModel, ElementSpec, EvalContext, InducedNoise, Layout, NoiseSource, Options,
    Record, Sink, Stamps, Tunable,
};
use ohmic_models::kit::{
    Adjustable, BOLTZMANN, Bias, Controls, Dual, NoiseList, Written, report, same_nodes,
};
use ohmic_models::limit;

use super::card::Card;
use super::evaluation::{BULK, CONTROLS, DRAIN, Evaluation, Flow, GATE, RISE, Setting};
use super::instance::{IDLE, Instance, OWN, SUBSTRATE};
use super::junction::{Junction, Warm};
use super::law::Law;
use super::wiring::{Nodes, Shape, Wiring};
use crate::common::noise::Noise;
use crate::notes::{Group, idle_on_element};

/// Positions of the terminals among the controls.
const OUTER_DRAIN: usize = 3;
const OUTER_SOURCE: usize = 4;

/// Resistances of gate and substrate below this one in ohm count as `LARGEST`
/// siemens.
const LEAST: f64 = 1e-3;
const LARGEST: f64 = 1e3;

/// Largest step of the temperature between two iterations in kelvin.
const LARGEST_STEP: f64 = 30.0;

/// A transistor.
#[derive(Clone, Debug)]
pub(super) struct Transistor {
    name: String,
    pub(super) card: Written<Card>,
    pub(super) instance: Instance,
    pub(super) parts: Parts,
    nodes: Nodes,
    pub(super) controls: Controls<CONTROLS>,
    /// The voltages of the junctions.
    ends: Controls<2>,
    threshold: StateSlot,
    stored: [ChargeSlot; 3],
    wiring: Wiring,
}

/// All that follows from the card, the element and the temperature.
#[derive(Clone, Debug)]
pub(super) struct Parts {
    pub(super) law: Law,
    /// Of source and drain, and at the temperature without heat of the transistor.
    junctions: [Junction; 2],
    still: [Warm; 2],
    /// Conductance of the gate, and those of the substrate.
    gate: f64,
    substrate: Option<[f64; 3]>,
    has_substrate_node: bool,
}

impl Parts {
    fn new(name: &str, card: &Card, instance: &Instance) -> SimResult<Self> {
        let law = Law::new(name, card, instance)?;
        let ends = &instance.junctions;
        let sizes =
            [[ends.source_area, ends.source_perimeter], [ends.drain_area, ends.drain_perimeter]];
        let junctions = [0, 1].map(|end| {
            let size = sizes[end].map(|given| given.unwrap_or(0.0));
            Junction::new(card, &law.p, law.inverse, end, size, law.size.whole_width)
        });
        let still = junctions.each_ref().map(|junction| junction.at(&law.heat(card, 0.0)));
        let on = |own: Option<i32>, of_card: bool| own.map_or(of_card, |on| on == 1);
        let (choices, plain) = (&card.choices, &card.plain);
        let ohm = law.size.gate_resistance;
        let gate = match on(instance.gate_resistance, choices.gate_resistance) {
            true if ohm > LEAST => 1.0 / ohm,
            true if ohm > 0.0 => LARGEST,
            _ => 0.0,
        };
        let ohms = [plain.rbpb, plain.rbpd, plain.rbps];
        let substrate =
            on(instance.substrate_resistance, choices.substrate_resistance).then(|| {
                std::array::from_fn(|index| {
                    let ohm = instance.substrate[index].unwrap_or(ohms[index]);
                    if ohm < LEAST { LARGEST } else { plain.gbmin + 1.0 / ohm }
                })
            });
        let has_substrate_node = on(instance.substrate_node, choices.substrate_node);
        Ok(Self { law, junctions, still, gate, substrate, has_substrate_node })
    }

    fn shape(&self, card: &Card) -> Shape {
        Shape {
            series: self.law.has_series(card),
            gate: self.gate > 0.0,
            substrate: self.substrate.is_some(),
            lags: card.choices.lags,
            heats: self.law.heats,
            has_substrate_node: self.has_substrate_node,
        }
    }

    /// The junctions where the transistor is `rise` kelvin warmer than its
    /// surroundings.
    pub(super) fn junctions(&self, card: &Card, rise: f64) -> [Warm; 2] {
        if !self.law.heats {
            return self.still.clone();
        }
        let heat = self.law.heat(card, rise);
        self.junctions.each_ref().map(|junction| junction.at(&heat))
    }
}

/// The step of the temperature that is allowed.
fn warmer(new: f64, old: f64) -> f64 {
    if (new - old).abs() > LARGEST_STEP { old + LARGEST_STEP.copysign(new - old) } else { new }
}

/// The voltages of the junctions where the bulk is one node.
fn ends_of(core: [f64; CONTROLS]) -> [f64; 2] {
    [core[BULK] - core[OUTER_SOURCE], core[BULK] - core[OUTER_DRAIN]]
}

impl Transistor {
    pub(super) fn new(
        spec: &ElementSpec,
        card: Written<Card>,
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut instance = Instance::read(spec)?;
        instance.temperature.update(&spec.name, options)?;
        let parts = Parts::new(&spec.name, &card, &instance)?;
        let (nodes, wiring) = Wiring::new(layout, spec, parts.shape(&card))?;
        Ok(Self {
            name: spec.name.clone(),
            controls: Controls::new(layout, nodes.core(), card.polarity),
            ends: Controls::new(layout, nodes.ends(), card.polarity),
            threshold: layout.state(),
            stored: std::array::from_fn(|_| layout.charge(&nodes.core())),
            wiring,
            card,
            instance,
            parts,
            nodes,
        })
    }

    /// The parsed card.
    pub(super) fn card(&self) -> &Card {
        &self.card
    }

    /// Whether the switches in `BY_ELEMENT` are on.
    pub(super) fn switches(&self) -> [bool; 4] {
        let parts = &self.parts;
        let has_substrate_node = self.nodes.substrate.is_some();
        let choices = &self.card.choices;
        let has_gate = self.instance.gate_resistance.map_or(choices.gate_resistance, |on| on == 1)
            && self.parts.law.size.gate_resistance != 0.0;
        [has_gate, parts.substrate.is_some(), parts.law.heats, has_substrate_node]
    }

    /// Parameters of the element that have no effect.
    pub(super) fn idle_on_element(&self) -> Vec<Group> {
        let [has_gate, has_substrate, ..] = self.switches();
        let mut idle =
            idle_on_element(has_gate, has_substrate, self.card.choices.variation, "rbpb rbpd rbps");
        idle.extend(IDLE);
        idle
    }

    fn refresh(&mut self) -> SimResult<()> {
        self.parts = Parts::new(&self.name, &self.card, &self.instance)?;
        Ok(())
    }

    pub(super) fn evaluate(&self, at: [f64; CONTROLS]) -> Evaluation {
        let setting = Setting {
            multiplier: self.instance.channel.multiplier,
            polarity: self.controls.polarity,
            has_substrate: self.nodes.substrate.is_some(),
        };
        self.parts.law.evaluate(&self.card, &setting, at)
    }

    /// Without a resistance the terminal is the inner node.
    fn joined(&self, mut at: [f64; CONTROLS]) -> [f64; CONTROLS] {
        if self.nodes.inner[1] == self.nodes.outer[1] {
            at[OUTER_DRAIN] = at[DRAIN];
        }
        if self.nodes.inner[0] == self.nodes.outer[0] {
            at[OUTER_SOURCE] = 0.0;
        }
        at
    }

    fn bias(&self, cx: &EvalContext<'_>, out: &mut impl Sink) -> (Bias<CONTROLS>, Bias<2>) {
        let (start, polarity) = (&self.instance.start, self.controls.polarity);
        let [gate, drain, bulk] = start.start(polarity, self.parts.law.first_threshold());
        let first = [gate, drain, bulk, drain, 0.0, 0.0, 0.0];
        let steps = self.parts.still.each_ref().map(Warm::step);
        let critical = steps.map(|step| step[1]);
        let core = self.controls.bias(
            cx,
            out,
            first,
            |new| {
                let [gate, drain, bulk, rest @ ..] = new;
                let [gate, drain, bulk] = start.over(polarity, [gate, drain, bulk]);
                let [outer_drain, outer_source, substrate, heat] = rest;
                self.joined([gate, drain, bulk, outer_drain, outer_source, substrate, heat])
            },
            |new, old| {
                let threshold = cx.state[self.threshold.index()];
                let of = |all: [f64; CONTROLS]| [all[GATE], all[DRAIN], all[BULK]];
                let [gate, drain, bulk] =
                    limit::transistor(of(new), of(old), threshold, steps[0][0], critical);
                let mut at = new;
                [at[GATE], at[DRAIN], at[BULK]] = [gate, drain, bulk];
                at[RISE] = warmer(new[RISE], old[RISE]);
                self.joined(at)
            },
        );
        let ends = self.ends.bias(
            cx,
            out,
            ends_of(first),
            |new| new,
            |new, old| {
                [0, 1].map(|end| limit::junction(new[end], old[end], steps[end][0], critical[end]))
            },
        );
        (core, ends)
    }

    /// What the solver has, for results.
    pub(super) fn solved(&self, cx: &EvalContext<'_>) -> ([f64; CONTROLS], [f64; 2]) {
        (self.controls.voltages(cx), self.ends.voltages(cx))
    }

    /// The currents into gate, drain, source, body, and the terminals of drain and
    /// source, without the junctions.
    fn currents(&self, at: [f64; CONTROLS], flows: &Evaluation) -> [Flow; 6] {
        let [to_source, to_drain, to_body] = flows.tunnelling;
        let [from_drain, from_source] = flows.surface;
        let [impact, in_drift] = flows.impact;
        let drain = flows.current + impact + from_drain - to_drain;
        let source = -flows.current + from_source - to_source;
        let outer_drain = in_drift + flows.raised;
        let outer_source = -flows.raised;
        let gate = to_source + to_drain + to_body;
        let body = -(impact + in_drift + from_drain + from_source + to_body);
        let mut inner = [source, drain];
        let mut outer = [outer_source, outer_drain];
        if flows.is_reversed {
            inner.reverse();
            outer.reverse();
        }
        let volts = Dual::variables(at);
        let across = [volts[OUTER_SOURCE], volts[OUTER_DRAIN] - volts[DRAIN]];
        for end in [0, 1] {
            if self.nodes.inner[end] != self.nodes.outer[end] {
                let through = across[end] / flows.series[end];
                inner[end] = inner[end] - through;
                outer[end] = outer[end] + through;
            }
        }
        [gate, inner[1], inner[0], body, outer[1], outer[0]]
    }

    /// The charges at the same nodes that follow the voltages at once.
    pub(super) fn charges(&self, flows: &Evaluation, with_channel: bool) -> [Flow; 6] {
        let mut rows = flows.edges;
        if with_channel {
            let acting = usize::from(!flows.is_reversed);
            let drain = flows.mobile * flows.share;
            rows.gate = rows.gate - (flows.bulk + flows.mobile);
            rows.inner[acting] = rows.inner[acting] + drain;
            rows.inner[1 - acting] = rows.inner[1 - acting] + flows.mobile - drain;
        }
        rows.at_nodes()
    }

    /// Adds the charges that lag behind, with their equations.
    fn lagging(
        &self,
        cx: &EvalContext<'_>,
        out: &mut impl Sink,
        offset: [f64; CONTROLS],
        flows: &Evaluation,
    ) {
        let Some(lag) = &self.wiring.lag else { return };
        let (polarity, m) = (self.controls.polarity, self.instance.channel.multiplier);
        let size = &self.parts.law.size;
        let farads = size.oxide * size.length * size.charge_width;
        let volts = lag.charges.map(|charge| polarity * cx.at(charge));
        let [.., channel, bulk] =
            Dual::<6>::variables([0.0, 0.0, 0.0, 0.0, volts[0], volts[1]]).map(|x| x * farads);
        let narrow = |flow: Flow| {
            let [gate, drain, body, .., heat] = flow.slope;
            Dual { value: flow.value, slope: [gate, drain, body, heat, 0.0, 0.0] }
        };
        let [slow, slow_bulk] = flows.delays.map(narrow);
        let offset = [offset[GATE], offset[DRAIN], offset[BULK], offset[RISE], 0.0, 0.0];
        let none = Dual::constant(0.0);
        let behind = (channel - narrow(flows.mobile)) / slow * m;
        let bulk_behind = (bulk - narrow(flows.bulk)) / slow_bulk * m;
        lag.web.currents(out, polarity, &offset, &[none, none, none, none, behind, bulk_behind]);
        if cx.at_rest {
            return;
        }
        let drain = channel * narrow(flows.share);
        let source = channel - drain;
        let (drain, source) = if flows.is_reversed { (source, drain) } else { (drain, source) };
        let rows = [-(bulk + channel), drain, source, bulk, channel, bulk].map(|x| x * m);
        lag.web.charges(out, polarity, &offset, &rows);
    }

    /// Adds the way of the heat.
    fn warm(&self, cx: &EvalContext<'_>, out: &mut impl Sink, at: &Bias<CONTROLS>, power: Flow) {
        let Some(heat) = &self.wiring.heat else { return };
        let (polarity, m) = (self.controls.polarity, self.instance.channel.multiplier);
        // The control of the temperature has the polarity as a factor too.
        heat.power.currents(out, polarity, &at.offset, &[power * (-m * polarity)]);
        heat.resistance.stamp(cx, out, self.parts.law.heat_conductance(m) * m);
        if !cx.at_rest {
            let [rise] = Dual::variables([cx.at(self.nodes.heat)]);
            let farads = self.parts.law.size.heating.capacitance;
            heat.capacitance.charge(out, 1.0, rise * (farads * m));
        }
    }

    /// Adds the junctions.
    fn junctions(&self, cx: &EvalContext<'_>, out: &mut impl Sink, rise: Bias<1>, ends: &Bias<2>) {
        let (polarity, m) = (self.controls.polarity, self.instance.channel.multiplier);
        let junctions = self.parts.junctions(&self.card, polarity * rise.at[0]);
        for (end, junction) in junctions.iter().enumerate() {
            let volts = ends.at[end];
            let step = [ends.offset[end], rise.offset[0]];
            let moved = |flow: Dual<2>| {
                let [by_volts, by_heat] = flow.slope;
                let slope = [by_volts * m, by_heat * polarity * m];
                Dual { value: flow.value * m, slope }.linearised(&step)
            };
            let leak = Dual { value: cx.gmin * volts, slope: [cx.gmin, 0.0] };
            let current = moved(junction.current(volts) + leak);
            self.wiring.junctions[end].current(out, polarity, current);
            if !cx.at_rest {
                self.wiring.junctions[end].charge(out, polarity, moved(junction.charge(volts)));
            }
        }
    }

    /// The noise of the channel, and what it induces in the gate.
    fn channel_noise(&self, list: &mut NoiseList<'_>, thermal: f64, flows: &Evaluation) {
        let m = self.instance.channel.multiplier;
        let noise = &flows.noise;
        let [source, drain] = self.nodes.inner;
        let ends = [drain, source];
        let density = m * thermal * noise.thermal;
        let farads = self.source_capacitance(flows);
        let Some(induced) = noise.induced.as_ref().filter(|induced| farads > induced.least) else {
            list.white("thermal_channel", ends, density);
            return;
        };
        // The end that acts as the drain is that where the current enters.
        let [drain, source] = if flows.is_reversed { [ends[1], ends[0]] } else { ends };
        // Far beyond all frequencies, so that the current grows with the frequency.
        let delay = 1e-20;
        let white = induced.factor * farads * farads / (delay * delay);
        let correlation = induced.correlation.clamp(-1.0, 1.0);
        let second = |share: f64| InducedNoise {
            from: source,
            to: self.nodes.gate,
            beside: Some((drain, flows.share.value)),
            white: m * white * share,
            delay,
        };
        let square = correlation * correlation;
        list.inducing("thermal_channel", [drain, source], density, second(square));
        list.inducing("induced_gate", [drain, source], 0.0, second(1.0 - square));
    }

    /// How much the charge of the gate falls with the voltage of the end that acts
    /// as the source, with all that the inner voltages control.
    fn source_capacitance(&self, flows: &Evaluation) -> f64 {
        let slope = self.charges(flows, true)[0].slope;
        if flows.is_reversed { -slope[DRAIN] } else { slope[GATE] + slope[DRAIN] + slope[BULK] }
    }
}

impl Transistor {
    /// Evaluates the equations.
    fn contribute(&self, cx: &EvalContext<'_>, out: &mut impl Sink) {
        let (at, ends) = self.bias(cx, out);
        let (polarity, m) = (self.controls.polarity, self.instance.channel.multiplier);
        let flows = self.evaluate(at.at);
        out.save(self.threshold, flows.threshold);
        let rows = self.currents(at.at, &flows).map(|flow| flow * m);
        self.wiring.core.currents(out, polarity, &at.offset, &rows);
        let rise = Bias { at: [at.at[RISE]], offset: [at.offset[RISE]] };
        self.junctions(cx, out, rise, &ends);
        self.wiring.gate.stamp(cx, out, self.parts.gate * m);
        if let (Some(ends), Some(siemens)) = (&self.wiring.substrate, self.parts.substrate) {
            for (conductance, siemens) in ends.iter().zip(siemens) {
                conductance.stamp(cx, out, siemens * m);
            }
        }
        self.warm(cx, out, &at, flows.power);
        self.lagging(cx, out, at.offset, &flows);
        if cx.at_rest {
            return;
        }
        let rows = self.charges(&flows, self.wiring.lag.is_none()).map(|charge| charge * m);
        self.wiring.core.charges(out, polarity, &at.offset, &rows);
        report(out, polarity, &self.stored, &[rows[0], rows[1], rows[3]]);
    }
}

impl DeviceModel for Transistor {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.instance.temperature.update(&self.name, options)?;
        self.refresh()
    }

    fn is_slow(&self) -> bool {
        true
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        self.contribute(cx, out);
    }

    fn record(&self, cx: &EvalContext<'_>, record: &mut Record) {
        self.contribute(cx, record);
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        let (volts, _) = self.solved(cx);
        let flows = self.evaluate(volts);
        let m = self.instance.channel.multiplier;
        let rise = self.controls.polarity * volts[RISE];
        let thermal = 4.0 * BOLTZMANN * (self.instance.temperature.kelvin() + rise);
        let mut list = NoiseList::new(&self.name, out);
        if self.card.choices.thermal {
            for (end, mechanism) in [(1, "thermal_rd"), (0, "thermal_rs")] {
                let ends = [self.nodes.outer[end], self.nodes.inner[end]];
                if ends[0] != ends[1] {
                    list.white(mechanism, ends, m * thermal / flows.series[end].value);
                }
            }
        }
        self.channel_noise(&mut list, thermal, &flows);
        let Noise { flicker, .. } = flows.noise;
        let ends = [self.nodes.inner[1], self.nodes.inner[0]];
        list.flicker(ends, volts[DRAIN], m * flicker, self.parts.law.p.falph);
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let mut next = self.clone();
        if !next.instance.set(&self.name, name, value)?
            && !next.card.change(name, value, |card| Card::read(&self.name, card))?
        {
            return Ok(false);
        }
        next.instance.channel.check_bin(&self.name, self.card.card(), next.instance.fingers)?;
        next.refresh()?;
        let shapes = [self.parts.shape(&self.card), next.parts.shape(&next.card)];
        same_nodes(&self.name, name, shapes[0] == shapes[1])?;
        *self = next;
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        let mut more = vec!["nf", "sa", "sb", "sd", "nsubcdfm"];
        more.extend(OWN);
        more.extend(SUBSTRATE);
        let mut list = self.instance.tunables(&more);
        list.extend(self.card.tunables());
        list
    }

    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let (volts, ends) = self.solved(cx);
        match name {
            "vgs" => return Some(volts[GATE]),
            "vds" => return Some(volts[DRAIN]),
            "vbs" => return Some(volts[BULK]),
            "vbd" => return Some(volts[BULK] - volts[DRAIN]),
            "deltemp" => return Some(self.controls.polarity * volts[RISE]),
            _ => {}
        }
        if let Some(value) = self.instance.get(name) {
            return Some(value);
        }
        self.result(name, volts, ends, &self.evaluate(volts))
    }
}
