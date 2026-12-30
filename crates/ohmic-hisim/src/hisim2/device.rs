//! One transistor in a circuit.
//!
//! How the parts add up at the nodes is derived from `hsm2ld.c` and `hsm2noi.c`
//! of HiSIM2 2.8.0 of Hiroshima University and STARC, and changed; see
//! `NOTICE.md`.

use ohmic_base::{SimResult, StateSlot};
use ohmic_device::{
    ChargeSlot, DeviceModel, ElementSpec, EvalContext, InducedNoise, Layout, NoiseSource, Options,
    Record, Sink, Stamps, Tunable,
};
use ohmic_models::kit::{
    Adjustable, BOLTZMANN, Bias, Controls, Dual, NoiseList, Written, report, same_nodes,
};
use ohmic_models::limit;

use super::card::{Card, Resistances};
use super::evaluation::Evaluation;
use super::instance::{Instance, SUBSTRATE};
use super::junction::Junction;
use super::law::Law;
use super::voltages::Bound;
use super::wiring::{Nodes, Shape, Wiring};
use crate::common::noise::Noise;
use crate::notes::{Group, idle_on_element};

/// Positions of the voltages among the controls.
const GATE: usize = 0;
const DRAIN: usize = 1;
const BODY: usize = 2;

/// Resistances below this one in ohm count as `LARGEST` siemens.
const LEAST: f64 = 1e-3;
const LARGEST: f64 = 1e3;

/// A transistor.
#[derive(Clone, Debug)]
pub(super) struct Transistor {
    name: String,
    card: Written<Card>,
    pub(super) instance: Instance,
    pub(super) parts: Parts,
    nodes: Nodes,
    pub(super) controls: Controls<3>,
    /// The voltages of the junctions where the substrate has resistances.
    ends: Option<Controls<2>>,
    threshold: StateSlot,
    stored: [ChargeSlot; 3],
    wiring: Wiring,
}

/// All that follows from the card, the element and the temperature.
#[derive(Clone, Debug)]
pub(super) struct Parts {
    pub(super) law: Law,
    /// Of source and drain.
    pub(super) junctions: [Junction; 2],
    /// Where the voltage of the bulk bends.
    bound: Bound,
    /// Of drain, source and gate, and those of the substrate.
    series: [f64; 3],
    substrate: Option<[f64; 5]>,
}

/// Where the transistor is evaluated: at the channel and at both junctions.
struct Where {
    core: Bias<3>,
    ends: Bias<2>,
}

/// Slopes by the voltages from the acting source as those by the voltages from
/// the source.
pub(super) fn turned(is_reversed: bool, flow: Dual<3>) -> Dual<3> {
    if !is_reversed {
        return flow;
    }
    let [gate, drain, body] = flow.slope;
    Dual { value: flow.value, slope: [gate, -(gate + drain + body), body] }
}

/// The voltages of the junctions where the substrate is one node.
fn ends_of([_, drain, body]: [f64; 3]) -> [f64; 2] {
    [body, body - drain]
}

/// The voltages from the end that acts as the source.
fn acting([gate, drain, body]: [f64; 3]) -> ([f64; 3], bool) {
    if drain < 0.0 {
        ([gate - drain, -drain, body - drain], true)
    } else {
        ([gate, drain, body], false)
    }
}

fn siemens(ohm: f64) -> f64 {
    if ohm > LEAST { 1.0 / ohm } else { LARGEST }
}

impl Parts {
    fn new(name: &str, card: &Card, instance: &Instance) -> SimResult<Self> {
        let law = Law::new(name, card, instance)?;
        let ends = &instance.junctions;
        let junction = |area: Option<f64>, perimeter: Option<f64>, is_drain| {
            let size = [area.unwrap_or(0.0), perimeter.unwrap_or(0.0)];
            Junction::new(card, &law.p, &law.heat, size, law.size.whole_width, is_drain)
        };
        let junctions = [
            junction(ends.source_area, ends.source_perimeter, false),
            junction(ends.drain_area, ends.drain_perimeter, true),
        ];
        let choices = &card.choices;
        let [drain, source] = match choices.resistances {
            Resistances::Nodes => {
                law.size.series.map(|ohm| if ohm > 0.0 { 1.0 / ohm } else { 0.0 })
            }
            _ => [0.0; 2],
        };
        let has_gate = instance.gate_resistance.map_or(choices.gate_resistance, |on| on == 1);
        let gate = if has_gate { siemens(law.size.gate_resistance) } else { 0.0 };
        let has_substrate =
            instance.substrate_resistance.map_or(choices.substrate_resistance, |on| on == 1);
        let plain = &card.plain;
        let ohms = [plain.rbpb, plain.rbpd, plain.rbps, plain.rbdb, plain.rbsb];
        let substrate = has_substrate.then(|| {
            std::array::from_fn(|index| {
                let ohm = instance.substrate[index].unwrap_or(ohms[index]);
                if ohm < LEAST { LARGEST } else { plain.gbmin + 1.0 / ohm }
            })
        });
        let bound = law.bound(card);
        Ok(Self { law, junctions, bound, series: [drain, source, gate], substrate })
    }

    fn shape(&self, card: &Card) -> Shape {
        Shape {
            series: self.series.map(|siemens| siemens > 0.0),
            substrate: self.substrate.is_some(),
            lags: card.choices.lags,
        }
    }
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
        let shape = parts.shape(&card);
        let (nodes, wiring) = Wiring::new(layout, spec, shape)?;
        let controls = Controls::new(layout, nodes.core(), card.polarity);
        let ends = shape.substrate.then(|| Controls::new(layout, nodes.ends(), card.polarity));
        Ok(Self {
            name: spec.name.clone(),
            controls,
            ends,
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
    pub(super) fn switches(&self) -> [bool; 2] {
        let choices = &self.card.choices;
        let has_gate = self.instance.gate_resistance.map_or(choices.gate_resistance, |on| on == 1)
            && self.parts.law.size.gate_resistance != 0.0;
        [has_gate, self.parts.substrate.is_some()]
    }

    /// Parameters of the element that have no effect.
    pub(super) fn idle_on_element(&self) -> Vec<Group> {
        let [has_gate, has_substrate] = self.switches();
        idle_on_element(
            has_gate,
            has_substrate,
            self.card.choices.variation,
            "rbpb rbpd rbps rbdb rbsb",
        )
    }

    fn refresh(&mut self) -> SimResult<()> {
        self.parts = Parts::new(&self.name, &self.card, &self.instance)?;
        Ok(())
    }

    fn evaluate(&self, volts: [f64; 3]) -> (Evaluation, bool) {
        let (volts, is_reversed) = acting(volts);
        (self.parts.law.evaluate(&self.card, volts, is_reversed), is_reversed)
    }

    fn bias(&self, cx: &EvalContext<'_>, out: &mut impl Sink) -> Where {
        let (start, polarity) = (&self.instance.start, self.controls.polarity);
        let first = start.start(polarity, self.parts.law.plain_threshold(&self.card, 0.0));
        let steps = self.parts.junctions.each_ref().map(Junction::step);
        let critical = steps.map(|step| step[1]);
        let core = self.controls.bias(
            cx,
            out,
            first,
            |new| start.over(polarity, new),
            |new, old| {
                let threshold = cx.state[self.threshold.index()];
                limit::transistor(new, old, threshold, steps[0][0], critical)
            },
        );
        let Some(ends) = &self.ends else {
            let ends = Bias { at: ends_of(core.at), offset: ends_of(core.offset) };
            return Where { core, ends };
        };
        let ends = ends.bias(
            cx,
            out,
            ends_of(first),
            |new| new,
            |new, old| {
                std::array::from_fn(|end| {
                    limit::junction(new[end], old[end], steps[end][0], critical[end])
                })
            },
        );
        Where { core, ends }
    }

    /// What the solver has, for results.
    pub(super) fn solved(&self, cx: &EvalContext<'_>) -> ([f64; 3], [f64; 2]) {
        let core = self.controls.voltages(cx);
        let ends = self.ends.as_ref().map_or_else(|| ends_of(core), |ends| ends.voltages(cx));
        (core, ends)
    }

    /// The currents into gate, drain, source and body, without the junctions.
    fn currents(flows: &Evaluation, is_reversed: bool) -> [Dual<3>; 4] {
        let turn = |flow: Dual<3>| turned(is_reversed, flow);
        let [current, impact] = [flows.current, flows.impact].map(turn);
        let [from_drain, from_source] = flows.surface.map(turn);
        let [to_source, to_drain, to_body] = flows.tunnelling.map(turn);
        let drain = current + impact + from_drain - to_drain;
        let source = -current + from_source - to_source;
        let gate = to_source + to_drain + to_body;
        let body = -(impact + from_source + from_drain + to_body);
        if is_reversed { [gate, source, drain, body] } else { [gate, drain, source, body] }
    }

    /// The charges of gate, drain, source and body that follow the voltages at
    /// once.
    pub(super) fn charges(
        &self,
        volts: [f64; 3],
        flows: &Evaluation,
        is_reversed: bool,
        with_channel: bool,
    ) -> [Dual<3>; 4] {
        let turn = |flow: Dual<3>| turned(is_reversed, flow);
        let none = Dual::constant(0.0);
        let (mut gate, mut drain, mut source) = (none, none, none);
        if with_channel {
            gate = -(flows.bulk + flows.mobile);
            drain = flows.mobile * flows.share;
            source = flows.mobile - drain;
        }
        let share = self.card.plain.qyrat;
        gate = gate + flows.lateral;
        drain = drain - flows.lateral * share;
        source = source - flows.lateral * (1.0 - share);
        let adds = self.card.choices.adds_overlap;
        if adds {
            let [at_source, at_drain, at_body] = flows.edges;
            gate = gate + at_source + at_drain + at_body;
            drain = drain - at_drain;
            source = source - at_source;
        }
        let [mut gate, drain, source] = [gate, drain, source].map(turn);
        let [mut drain, mut source] = if is_reversed { [source, drain] } else { [drain, source] };
        if adds && self.parts.law.solves_overlap(&self.card) {
            for (end, charge) in [&mut source, &mut drain].into_iter().enumerate() {
                let [whole, diffusion] = self.overlap(volts, end);
                gate = gate - whole;
                *charge = *charge + diffusion;
            }
        }
        [gate, drain, source, -(gate + drain + source)]
    }

    /// The charge below the overlap with source or drain, and the part of it that
    /// is there.
    fn overlap(&self, volts: [f64; 3], end: usize) -> [Dual<3>; 2] {
        let [gate, drain, body] = Dual::variables(volts);
        let node = if end == 0 { Dual::constant(0.0) } else { drain };
        let inner = [gate - body, node - body];
        let at = inner.map(|volts| volts.value);
        let found = self.parts.law.overlap(&self.card, self.parts.bound, at);
        [found.whole, found.diffusion].map(|charge| charge.compose(&inner))
    }

    /// Adds the charges that lag behind, with their equations.
    fn lagging(
        &self,
        cx: &EvalContext<'_>,
        out: &mut impl Sink,
        offset: [f64; 3],
        flows: &Evaluation,
        is_reversed: bool,
    ) {
        let Some(lag) = &self.wiring.lag else { return };
        let (polarity, m) = (self.controls.polarity, self.instance.channel.multiplier);
        let size = &self.parts.law.size;
        let farads = size.oxide * size.length * size.whole_width;
        let volts = lag.charges.map(|charge| polarity * cx.at(charge));
        let [_, _, _, channel, bulk] =
            Dual::<5>::variables([0.0, 0.0, 0.0, volts[0], volts[1]]).map(|x| x * farads);
        let wide = |flow: Dual<3>| turned(is_reversed, flow).lift::<5>([0, 1, 2]);
        let [slow, slow_bulk] = flows.delays.map(wide);
        let offset = [offset[0], offset[1], offset[2], 0.0, 0.0];
        let none = Dual::constant(0.0);
        let rows = [
            none,
            none,
            none,
            none,
            (channel - wide(flows.mobile)) / slow * m,
            (bulk - wide(flows.bulk)) / slow_bulk * m,
        ];
        lag.web.currents(out, polarity, &offset, &rows);
        if cx.at_rest {
            return;
        }
        let drain = channel * wide(flows.share);
        let source = channel - drain;
        let (drain, source) = if is_reversed { (source, drain) } else { (drain, source) };
        let rows = [-(bulk + channel), drain, source, bulk, channel, bulk].map(|x| x * m);
        lag.web.charges(out, polarity, &offset, &rows);
    }

    /// The noise of the channel, and what it induces in the gate.
    fn channel_noise(
        &self,
        list: &mut NoiseList<'_>,
        thermal: f64,
        volts: [f64; 3],
        flows: &Evaluation,
        is_reversed: bool,
    ) {
        let m = self.instance.channel.multiplier;
        let noise = &flows.noise;
        let ends = [self.nodes.drain, self.nodes.source];
        let conductance = self.with_series(noise.thermal);
        let farads = self.source_capacitance(volts, flows, is_reversed);
        let Some(induced) = noise.induced.as_ref().filter(|induced| farads > induced.least) else {
            list.white("thermal_channel", ends, m * thermal * conductance);
            return;
        };
        // The end that acts as the drain is that where the current enters.
        let [drain, source] = if is_reversed { [ends[1], ends[0]] } else { ends };
        // Far beyond all frequencies, so that the current grows with the frequency.
        let delay = 1e-20;
        let density = induced.factor * farads * farads / (delay * delay);
        let correlation = induced.correlation.clamp(-1.0, 1.0);
        let second = |white: f64| InducedNoise {
            from: source,
            to: self.nodes.gate,
            beside: Some((drain, flows.share.value)),
            white: m * white,
            delay,
        };
        list.inducing(
            "thermal_channel",
            [drain, source],
            m * thermal * conductance,
            second(density * correlation * correlation),
        );
        list.inducing(
            "induced_gate",
            [drain, source],
            0.0,
            second(density * (1.0 - correlation * correlation)),
        );
    }

    /// The conductance with the noise of the channel, behind the resistances that
    /// are solved with it.
    fn with_series(&self, conductance: f64) -> f64 {
        let choices = &self.card.choices;
        let [drain, source] = self.parts.law.size.series;
        let counts = matches!(choices.resistances, Resistances::Solved | Resistances::Formula);
        if !counts || drain <= 0.0 {
            return conductance;
        }
        if source <= 0.0 { 0.0 } else { conductance / (1.0 + conductance * (drain + source)) }
    }

    /// How much the charge of the gate falls with the voltage of the end that acts
    /// as the source, with all that belongs to the transistor.
    fn source_capacitance(&self, volts: [f64; 3], flows: &Evaluation, is_reversed: bool) -> f64 {
        let slope = self.charges(volts, flows, is_reversed, true)[GATE].slope;
        if is_reversed { -slope[DRAIN] } else { slope.iter().sum() }
    }
}

impl Transistor {
    /// Evaluates the equations.
    fn contribute(&self, cx: &EvalContext<'_>, out: &mut impl Sink) {
        let at = self.bias(cx, out);
        let (polarity, m) = (self.controls.polarity, self.instance.channel.multiplier);
        let (flows, is_reversed) = self.evaluate(at.core.at);
        out.save(self.threshold, flows.threshold);
        let rows = Self::currents(&flows, is_reversed).map(|flow| flow * m);
        self.wiring.core.currents(out, polarity, &at.core.offset, &rows);
        for (end, junction) in self.parts.junctions.iter().enumerate() {
            let volts = at.ends.at[end];
            let current =
                junction.current(volts) + Dual { value: cx.gmin * volts, slope: [cx.gmin] };
            let moved = (current * m).linearised(&[at.ends.offset[end]]);
            self.wiring.junctions[end].current(out, polarity, moved);
        }
        for (series, siemens) in self.wiring.series.iter().zip(self.parts.series) {
            series.stamp(cx, out, siemens * m);
        }
        if let (Some(ends), Some(siemens)) = (&self.wiring.substrate, self.parts.substrate) {
            for (conductance, siemens) in ends.iter().zip(siemens) {
                conductance.stamp(cx, out, siemens * m);
            }
        }
        self.lagging(cx, out, at.core.offset, &flows, is_reversed);
        if cx.at_rest {
            return;
        }
        let with_channel = self.wiring.lag.is_none();
        let rows =
            self.charges(at.core.at, &flows, is_reversed, with_channel).map(|charge| charge * m);
        self.wiring.core.charges(out, polarity, &at.core.offset, &rows);
        report(out, polarity, &self.stored, &[rows[0], rows[1], rows[3]]);
        for (end, junction) in self.parts.junctions.iter().enumerate() {
            let charge = junction.charge(at.ends.at[end]) * m;
            let moved = charge.linearised(&[at.ends.offset[end]]);
            self.wiring.junctions[end].charge(out, polarity, moved);
        }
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
        let (flows, is_reversed) = self.evaluate(volts);
        let m = self.instance.channel.multiplier;
        let thermal = 4.0 * BOLTZMANN * self.instance.temperature.kelvin();
        let mut list = NoiseList::new(&self.name, out);
        for (index, mechanism) in ["thermal_rd", "thermal_rs"].into_iter().enumerate() {
            if let Some(ends) = self.wiring.series[index].ends() {
                list.white(mechanism, ends, m * thermal * self.parts.series[index]);
            }
        }
        self.channel_noise(&mut list, thermal, volts, &flows, is_reversed);
        let Noise { flicker, .. } = flows.noise;
        let ends = [self.nodes.drain, self.nodes.source];
        list.flicker(ends, volts[DRAIN], m * flicker, self.card.plain.falph);
        let [drain, source] = if is_reversed { [ends[1], ends[0]] } else { ends };
        let [to_source, to_drain, to_body] = flows.tunnelling.map(|flow| m * flow.value);
        list.shot("shot_igs", [self.nodes.gate, source], to_source);
        list.shot("shot_igd", [self.nodes.gate, drain], to_drain);
        list.shot("shot_igb", [self.nodes.gate, self.nodes.body], to_body);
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
        let mut more = vec!["nf", "sa", "sb", "sd", "sca", "scb", "scc", "nsubcdfm", "mphdfm"];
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
            "vbs" => return Some(volts[BODY]),
            "vbd" => return Some(volts[BODY] - volts[DRAIN]),
            _ => {}
        }
        if let Some(value) = self.instance.get(name) {
            return Some(value);
        }
        let (flows, is_reversed) = self.evaluate(volts);
        self.result(name, volts, ends, &flows, is_reversed)
    }
}
