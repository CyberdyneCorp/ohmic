//! A BSIM4 transistor in a circuit.
//!
//! Derived from `b4ld.c`, `b4acld.c` and `b4noi.c` of BSIM4 4.8.3 of the UC
//! Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use std::sync::Arc;

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{
    DeviceModel, ElementSpec, EvalContext, InducedNoise, Layout, NoiseSource, Options, Record,
    Sink, Stamps, Tunable,
};
use ohmic_models::kit::{Bias, Dual, NoiseList, Totals, Written, report, same_nodes};
use ohmic_models::limit;

use super::card::Card;
use super::instance::Instance;
use super::laws::{Currents, Laws};
use super::nodes::{GateNodes, LateCharge, LateSignal, Nodes, Outer, Shape, with_first};
use super::noise::ThermalNoise;
use crate::common::{
    Adjustable, Alike, BULK, DRAIN, GATE, Mode, Notes, Partition, bulk_voltages, from_bulk,
    from_drain,
};
use crate::version::Bsim4;

/// Thermal voltage at 27 °C, and the voltage above which the steps of a junction
/// are limited: that of a junction with 10 fA.
const JUNCTION_STEP: [f64; 2] = [0.025_865, 0.728_4];

/// Conductance in S that turns lagging quantities into currents.
const LATE: f64 = 1e-3;

/// A charge of the channel below this many volts on its capacitance divides
/// between source and drain in fixed shares.
const SMALLEST_CHARGE: f64 = 1e-5;

/// One transistor.
#[derive(Clone, Debug)]
pub(super) struct Transistor {
    pub(super) name: String,
    pub(super) card: Written<Card>,
    pub(super) release: Bsim4,
    /// These two are shared with transistors that are equal.
    pub(super) instance: Arc<Instance>,
    pub(super) laws: Arc<Laws>,
    pub(super) nodes: Nodes,
    pub(super) shape: Shape,
}

impl Transistor {
    /// Builds a transistor. `terminals` are drain, gate, source and bulk.
    pub(super) fn new(
        spec: &ElementSpec,
        terminals: [Unknown; 4],
        card: Written<Card>,
        mut instance: Instance,
        options: &Options,
        layout: &mut dyn Layout,
        (alike, notes): (&mut Alike<Instance, Laws>, &mut Notes),
    ) -> SimResult<Self> {
        instance.temperature.update(&spec.name, options)?;
        let size = [instance.channel.length, instance.channel.width];
        let make =
            |instance: &Instance, notes: &mut Notes| Self::laws(&spec.name, &card, instance, notes);
        let (instance, laws) = alike.get(&*card, size, instance, notes, make)?;
        let shape = Shape::of(&card, &instance, &laws.diffusions, [options.with_noise; 2]);
        Ok(Self {
            name: spec.name.clone(),
            release: card.release,
            nodes: Nodes::new(layout, &spec.name, terminals, shape, card.polarity),
            card,
            instance,
            laws,
            shape,
        })
    }

    fn laws(name: &str, card: &Card, instance: &Instance, notes: &mut Notes) -> SimResult<Laws> {
        let heating = instance.temperature.heating(name, card.nominal)?;
        Laws::new(name, card, instance, heating, notes)
    }

    fn refresh(&mut self) -> SimResult<()> {
        let laws = Self::laws(&self.name, &self.card, &self.instance, &mut Notes::default())?;
        self.laws = Arc::new(laws);
        Ok(())
    }

    /// Factors on all currents and on all charges.
    pub(super) fn factors(&self) -> [f64; 2] {
        let count = self.instance.channel.multiplier;
        [count * self.instance.factors.current, count * self.instance.factors.charge]
    }

    /// Whether the charge, and whether current and charges in AC analysis lag
    /// behind now. As in ngspice, `trnqsmod` has no effect in AC analysis.
    fn late(&self, cx: &EvalContext<'_>) -> [bool; 2] {
        let [charge, signals] = self.shape.late;
        [charge && !cx.small_signal, signals && cx.small_signal]
    }

    /// Limits the step from the voltages of the last iteration.
    fn limit(&self, new: [f64; 3], old: [f64; 3]) -> [f64; 3] {
        let [scale, critical] = JUNCTION_STEP;
        limit::transistor(new, old, self.laws.threshold_at(old), scale, [critical; 2])
    }

    /// Adds the static currents. Those of the late quantities come elsewhere.
    fn add_currents(
        &self,
        cx: &EvalContext<'_>,
        out: &mut impl Sink,
        bias: &Bias<3>,
        currents: &Currents,
        junctions: Option<[Dual<1>; 2]>,
    ) {
        let [factor, _] = self.factors();
        let polarity = self.card.polarity;
        let mut totals = Totals::new(&bias.offset);
        if !self.late(cx)[1] {
            totals.add_to_centre(DRAIN, currents.channel * factor);
        }
        if self.card.choices.gate_current != 0 || self.card.choices.bulk_current {
            let [source, drain, bulk] = currents.gate.map(|current| current * factor);
            totals.add_to_centre(GATE, source);
            totals.add_between(GATE, DRAIN, drain);
            totals.add_between(GATE, BULK, bulk);
        }
        let [source, drain] = currents.into_bulk.map(|current| current * factor);
        totals.add_from_centre(BULK, source);
        totals.add_between(DRAIN, BULK, drain);
        if let Some(junctions) = junctions {
            let [source, drain] = from_bulk(junctions);
            totals.add_to_centre(BULK, source);
            totals.add_between(BULK, DRAIN, drain);
        }
        self.nodes.star.currents(out, polarity, &totals);
        self.add_resistances(cx, out, bias, currents);
    }

    /// Adds the currents through the resistances of gate, source and drain.
    fn add_resistances(
        &self,
        cx: &EvalContext<'_>,
        out: &mut impl Sink,
        bias: &Bias<3>,
        currents: &Currents,
    ) {
        let [factor, _] = self.factors();
        let polarity = self.card.polarity;
        for (end, outer) in self.nodes.outer.iter().enumerate() {
            match outer {
                Outer::Wire => {}
                Outer::Fixed(series) => {
                    series.stamp(cx, out, self.laws.series[end] * factor);
                }
                Outer::Biased(flow, [from, to]) => {
                    let conductance = self.outer_conductance(end, bias.at);
                    let offset = from_end(end, bias.offset);
                    let conductance = conductance.linearised(&offset) * factor;
                    let over = polarity * cx.across(*from, *to);
                    let mut current = (conductance * over).lift([1, 2]);
                    current.slope[0] = conductance.value;
                    flow.current(out, polarity, current);
                }
            }
        }
        let through = |ends: &[Unknown; 2]| {
            let conductance = currents.to_channel.linearised(&bias.offset) * factor;
            let over = polarity * cx.across(ends[0], ends[1]);
            with_first(conductance * over, conductance.value)
        };
        let electrode = self.laws.gate.electrode * factor;
        match &self.nodes.gate {
            GateNodes::Wire => {}
            GateNodes::Fixed(fixed) => fixed.stamp(cx, out, electrode),
            GateNodes::Biased(flow, ends) => flow.current(out, polarity, through(ends)),
            GateNodes::Middle { fixed, biased, ends, .. } => {
                fixed.stamp(cx, out, electrode);
                biased.current(out, polarity, through(ends));
            }
        }
    }

    /// Conductance in series with source or drain, by the voltages of gate and
    /// bulk above it.
    fn outer_conductance(&self, end: usize, at: [f64; 3]) -> Dual<2> {
        self.laws.outer.conductance(end, self.laws.series[end], from_end(end, at))
    }

    /// Adds the charges, and reports those of the terminals.
    fn add_charges(
        &self,
        cx: &EvalContext<'_>,
        out: &mut impl Sink,
        bias: &Bias<3>,
        currents: &Currents,
        junctions: Option<[Dual<1>; 2]>,
    ) {
        let [_, factor] = self.factors();
        let polarity = self.card.polarity;
        let channel = self.laws.charges(bias.at, currents).map(|charge| charge * factor);
        let mut totals = Totals::new(&bias.offset);
        let [late_charge, late_signals] = self.late(cx);
        let [mut gate, mut bulk, mut drain] = channel;
        if late_charge {
            [gate, bulk, drain] = [Dual::constant(0.0); 3];
        }
        if late_signals {
            // Only the charge of the bulk follows at once.
            totals.add_between(BULK, GATE, bulk);
        } else {
            totals.add_to_centre(GATE, gate);
            totals.add_to_centre(BULK, bulk);
            totals.add_to_centre(DRAIN, drain);
        }
        let [over_source, over_drain, over_bulk] =
            self.overlaps(cx, out, bias.at).map(|charge| charge * factor);
        totals.add_to_centre(GATE, over_source);
        totals.add_between(GATE, DRAIN, over_drain);
        totals.add_between(GATE, BULK, over_bulk);
        let junctions = junctions.map_or([Dual::constant(0.0); 2], from_bulk);
        totals.add_to_centre(BULK, junctions[0]);
        totals.add_between(BULK, DRAIN, junctions[1]);
        self.nodes.star.charges(out, polarity, &totals);
        let stored = [
            gate + over_source + over_drain + over_bulk,
            bulk - over_bulk,
            drain - over_drain,
            junctions[0],
            junctions[1],
        ];
        report(out, polarity, &self.nodes.stored, &stored);
        if let Some(late) = &self.nodes.late_charge {
            self.add_late_charge(cx, out, bias, currents, (late, channel));
        }
        if let Some(late) = &self.nodes.late_signals {
            self.add_late_signals(cx, out, bias, currents, (late, channel));
        }
    }

    /// The charges between gate and source, drain and bulk by their overlaps.
    /// Those on a gate node of their own are added here instead.
    fn overlaps(&self, cx: &EvalContext<'_>, out: &mut impl Sink, at: [f64; 3]) -> [Dual<3>; 3] {
        let [vgs, vds, vbs] = at;
        let over = |volts: [f64; 3]| {
            let bulk =
                Dual { value: volts[2] * self.laws.bulk_overlap, slope: [self.laws.bulk_overlap] };
            let [source, drain] = &self.laws.overlaps;
            [source.charge(volts[0]), drain.charge(volts[1]), bulk]
        };
        let GateNodes::Middle { ends: [middle, _], overlaps, .. } = &self.nodes.gate else {
            let [source, drain, bulk] = over([vgs, vgs - vds, vgs - vbs]);
            let by = bulk.slope[0];
            let bulk = Dual { value: bulk.value, slope: [by, 0.0, -by] };
            return [source.lift([GATE]), from_drain(drain, GATE), bulk];
        };
        let polarity = self.card.polarity;
        let [_, drain, bulk] = self.nodes.points;
        let volts = if cx.from_initial_conditions {
            [vgs, vgs - vds, vgs - vbs]
        } else {
            [self.nodes.source, drain, bulk].map(|node| polarity * cx.across(*middle, node))
        };
        let [_, factor] = self.factors();
        for (flow, charge) in overlaps.iter().zip(over(volts)) {
            flow.charge(out, polarity, charge * factor);
        }
        [Dual::constant(0.0); 3]
    }

    /// Adds the charge of the channel that follows with a delay.
    fn add_late_charge(
        &self,
        cx: &EvalContext<'_>,
        out: &mut impl Sink,
        bias: &Bias<3>,
        currents: &Currents,
        (late, [gate, bulk, drain]): (&LateCharge, [Dual<3>; 3]),
    ) {
        let [_, factor] = self.factors();
        let polarity = self.card.polarity;
        if !self.late(cx)[0] {
            let own = with_first(Dual::constant(cx.at(late.unknown)), 1.0);
            late.equation.current(out, 1.0, own);
            return;
        }
        let whole = self.laws.gate.channel * factor;
        let missing = polarity * cx.at(late.unknown);
        let channel = -(gate + bulk);
        let current = |conductance: Dual<3>| {
            let conductance = conductance.linearised(&bias.offset);
            with_first(conductance * missing, conductance.value)
        };
        let conductance = currents.to_channel * factor;
        late.equation.current(out, polarity, current(conductance));
        let stored = with_first(-channel.linearised(&bias.offset), whole);
        late.equation.charge(out, polarity, stored + missing * whole);
        let share = if channel.value.abs() <= SMALLEST_CHARGE * whole {
            let share = self.card.channel.partition.map_or(0.0, Partition::drain_share);
            let share = if currents.mode == Mode::Forward { share } else { 1.0 - share };
            Dual::constant(share)
        } else {
            drain / channel
        };
        late.ends[1].current(out, polarity, current(conductance * share));
        late.ends[0].current(out, polarity, current(conductance * (1.0 - share)));
    }

    /// Adds the current and the charges of the channel that lag behind in AC
    /// analysis. Elsewhere these equations only keep their unknowns defined.
    fn add_late_signals(
        &self,
        cx: &EvalContext<'_>,
        out: &mut impl Sink,
        bias: &Bias<3>,
        currents: &Currents,
        (late, [gate, bulk, drain]): (&[LateSignal; 3], [Dual<3>; 3]),
    ) {
        let [by_current, by_charge] = self.factors();
        let polarity = self.card.polarity;
        let delay = self.laws.gate.channel / currents.to_channel.value;
        let whole = self.laws.gate.channel * by_charge;
        let source = -(gate + bulk + drain);
        let quantities =
            [currents.channel * by_current, drain * (LATE / whole), source * (LATE / whole)];
        for (index, (signal, quantity)) in late.iter().zip(quantities).enumerate() {
            let own = polarity * cx.at(signal.unknown);
            let equation = with_first(-quantity.linearised(&bias.offset), LATE) + own * LATE;
            signal.equation.current(out, polarity, equation);
            if !self.late(cx)[1] {
                continue;
            }
            let lag = Dual { value: 0.0, slope: [delay * LATE, 0.0, 0.0, 0.0] };
            signal.equation.charge(out, polarity, lag);
            if index == 0 {
                signal.flow.current(out, polarity, Dual { value: LATE * own, slope: [LATE] });
            } else {
                signal.flow.charge(out, polarity, Dual { value: whole * own, slope: [whole] });
            }
        }
    }
}

/// The voltages of gate and bulk above source or drain.
fn from_end(end: usize, [vgs, vds, vbs]: [f64; 3]) -> [f64; 2] {
    if end == 0 { [vgs, vbs] } else { [vgs - vds, vbs - vds] }
}

impl Transistor {
    /// Evaluates the equations.
    fn contribute(&self, cx: &EvalContext<'_>, out: &mut impl Sink) {
        let (initial, polarity) = (&self.instance.initial, self.card.polarity);
        let bias = self.nodes.controls.bias(
            cx,
            out,
            initial.start(polarity, self.laws.threshold),
            |new| initial.over(polarity, new),
            |new, old| self.limit(new, old),
        );
        let currents = self.laws.currents(bias.at);
        let [by_current, by_charge] = self.factors();
        let gmin = cx.gmin;
        let laws = &self.laws.junctions;
        if let Some(body) = &self.nodes.body {
            let [scale, critical] = JUNCTION_STEP;
            let biases = body.bias(cx, out, bulk_voltages(bias.at), |new, old| {
                limit::junction(new, old, scale, critical)
            });
            for (end, bias) in biases.iter().enumerate() {
                let current = laws[end].current(bias.at[0], gmin) * by_current;
                let flow = &body.junctions[end];
                flow.current(out, polarity, current.linearised(&bias.offset));
                if !cx.at_rest {
                    let charge = laws[end].charge(bias.at[0]) * by_charge;
                    flow.charge(out, polarity, charge.linearised(&bias.offset));
                }
            }
            for (resistance, siemens) in body.resistances.iter().zip(self.laws.body.siemens) {
                resistance.stamp(cx, out, siemens * by_current);
            }
        }
        let volts = bulk_voltages(bias.at);
        let inside = self.nodes.body.is_none();
        let flowing =
            inside.then(|| [0, 1].map(|end| laws[end].current(volts[end], gmin) * by_current));
        self.add_currents(cx, out, &bias, &currents, flowing);
        // The late quantities have equations that hold at rest as well.
        if cx.at_rest && self.shape.late == [false; 2] {
            return;
        }
        let stored = inside.then(|| [0, 1].map(|end| laws[end].charge(volts[end]) * by_charge));
        self.add_charges(cx, out, &bias, &currents, stored);
    }
}

impl DeviceModel for Transistor {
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

    fn lacks_noise(&self) -> bool {
        self.shape.lacks_noise
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        let at = self.nodes.controls.voltages(cx);
        let currents = self.laws.currents(at);
        let [factor, _] = self.factors();
        let heat = self.instance.temperature.thermal_noise();
        let mut list = NoiseList::new(&self.name, out);
        let vds = at[1].abs();
        let thermal = self.laws.noise.thermal(&currents, vds);
        let acting = if currents.mode == Mode::Forward { 0 } else { 1 };
        for (end, name) in [(1, "thermal_rd"), (0, "thermal_rs")] {
            let Some(ends) = self.nodes.outer[end].ends() else { continue };
            let siemens = if self.shape.outer {
                self.outer_conductance(end, at).value
            } else {
                self.laws.series[end]
            };
            let more = if end == acting { thermal.at_source(siemens) } else { 1.0 };
            list.white(name, ends, heat * factor * siemens * more);
        }
        self.gate_noise(&currents, heat * factor, &mut list);
        if let Some(body) = &self.nodes.body {
            let names =
                ["thermal_rbpb", "thermal_rbps", "thermal_rbpd", "thermal_rbsb", "thermal_rbdb"];
            let law = &self.laws.body;
            for (index, resistance) in
                body.resistances.iter().enumerate().filter(|(i, _)| law.noisy[*i])
            {
                list.white(names[index], resistance.ends(), heat * factor * law.siemens[index]);
            }
        }
        let [gate, drain, bulk] = self.nodes.points;
        let source = self.nodes.source;
        self.channel_noise(&thermal, currents.mode, heat * factor, &mut list);
        let (density, exponent) = self.laws.noise.flicker(&currents, vds);
        let count = self.instance.channel.multiplier * self.instance.factors.flicker;
        list.flicker([drain, source], at[1], density * count, exponent);
        let names = ["shot_igs", "shot_igd", "shot_igb"];
        for ((name, node), current) in
            names.into_iter().zip([source, drain, bulk]).zip(currents.gate)
        {
            list.shot(name, [gate, node], current.value * factor);
        }
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let mut next = self.clone();
        let release = self.release;
        if !Arc::make_mut(&mut next.instance).set(&self.name, name, value)?
            && !next.card.change(name, value, |card| Card::read(&self.name, card, release))?
        {
            return Ok(false);
        }
        next.instance.check_fingers(&self.name)?;
        next.instance.channel.check_bin(&self.name, self.card.card(), next.instance.fingers)?;
        next.refresh()?;
        next.shape =
            Shape::of(&next.card, &next.instance, &next.laws.diffusions, self.shape.series);
        same_nodes(&self.name, name, next.shape == self.shape)?;
        *self = next;
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        let mut list =
            self.instance.tunables(&["sa", "sb", "sc", "sd", "sca", "scb", "scc", "xgw"]);
        list.extend(self.card.tunables());
        list
    }

    /// Everything has the sign of an n-channel device, as in ngspice, and what
    /// belongs to the channel is seen from the end that acts as the source.
    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        self.instance
            .get(name)
            .or_else(|| self.query_channel(name, cx))
            .or_else(|| self.query_charge(name, cx))
    }
}

impl Transistor {
    /// Thermal noise of the channel. `heat` is its density for 1 S.
    fn channel_noise(
        &self,
        thermal: &ThermalNoise,
        mode: Mode,
        heat: f64,
        list: &mut NoiseList<'_>,
    ) {
        let [gate, drain, _] = self.nodes.points;
        let source = self.nodes.source;
        let channel = heat * thermal.channel;
        let Some(induced) = thermal.induced else {
            return list.white("thermal_channel", [drain, source], channel);
        };
        let ends = if mode == Mode::Forward { [drain, source] } else { [source, drain] };
        let into_gate = InducedNoise {
            from: gate,
            to: ends[1],
            beside: None,
            white: channel,
            delay: induced.delay,
        };
        list.white("thermal_channel", ends, channel * (1.0 - induced.share));
        list.inducing("thermal_induced", ends, channel * induced.share, into_gate);
    }

    fn gate_noise(&self, currents: &Currents, heat: f64, list: &mut NoiseList<'_>) {
        let electrode = self.laws.gate.electrode;
        match &self.nodes.gate {
            GateNodes::Wire => {}
            GateNodes::Fixed(fixed) | GateNodes::Middle { fixed, .. } => {
                list.white("thermal_rg", fixed.ends(), heat * electrode);
            }
            GateNodes::Biased(_, ends) => {
                // As in ngspice, where the conductance of both in series takes the
                // place of that to the channel alone. In 4.5 there is no share.
                let share = if self.release == Bsim4::V4_5 {
                    1.0
                } else {
                    1.0 / (1.0 + electrode / currents.to_channel.value)
                };
                list.white("thermal_rg", *ends, heat * electrode * share * share);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bsim4::Builder;
    use crate::common::transistors;
    use crate::version::Bsim4;

    #[test]
    fn equal_transistors_share_their_laws() {
        let (mut layout, specs) = transistors(54.0);
        let (mut builder, options) = (Builder::default(), Options::default());
        for spec in &specs {
            builder.add(spec, Bsim4::V4_8, &options, &mut layout, &mut Vec::new()).unwrap();
        }
        let mut all = builder.devices;
        for one in &mut all {
            // As a batch does, which knows the temperature last.
            one.set_temperature(&options).unwrap();
        }
        let is_same = |a: usize, b: usize| Arc::ptr_eq(&all[a].laws, &all[b].laws);
        assert_eq!([is_same(0, 1), is_same(0, 2)], [true, false]);
        assert!(all[0].set_parameter("w", 3e-6).unwrap());
        assert_eq!([all[0].instance.channel.width, all[1].instance.channel.width], [3e-6, 1e-6]);
        // Kilobytes if every transistor has laws of its own.
        assert!(size_of::<Transistor>() <= 700);
    }
}
