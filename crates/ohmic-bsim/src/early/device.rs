//! One BSIM1 or BSIM2 transistor in a circuit.
//!
//! How the parts add up at the terminals is derived from `b1ld.c`, `b1noi.c`,
//! `b2ld.c` and `b2noi.c` of the University of California, Berkeley, and
//! changed; see `NOTICE.md`.

use ohmic_base::{SimResult, StateSlot, Unknown};
use ohmic_device::{
    ChargeSlot, DeviceModel, ElementSpec, EvalContext, Layout, NoiseSource, Options, Stamps,
    Tunable,
};
use ohmic_models::kit::{
    Controls, Dual, InstanceTemperature, NoiseList, Reader, Series, Star, Totals, Written, report,
    same_nodes,
};
use ohmic_models::limit;

use super::bsim1::THERMAL;
use super::card::{Card, Conduction, Junction, Size};
use crate::common::{
    Adjustable, BULK, Channel, Charges, DRAIN, Field, GATE, InitialVoltages, Junctions, Mode,
    bulk_voltages, from_bulk,
};

/// Exponent above which a junction continues along the tangent, so that no bias
/// overflows.
const LARGEST: f64 = 150.0;

/// What an `M` element gives.
#[derive(Clone, Copy, Debug)]
struct Instance {
    /// Length and width in metres, and the number of transistors in parallel.
    channel: Channel,
    junctions: Junctions,
    initial: InitialVoltages,
    /// Only for the noise.
    temperature: InstanceTemperature,
}

impl Instance {
    /// Reads all parameters of `spec`. Any other one is an error.
    fn read(spec: &ElementSpec) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let r = &mut reader;
        let instance = Self {
            channel: Channel::bare(r)?,
            junctions: Junctions::read(r)?,
            initial: InitialVoltages::read(r)?,
            temperature: InstanceTemperature::read(r)?,
        };
        reader.finish(&[])?;
        Ok(instance)
    }
}

impl Adjustable for Instance {
    fn field(&mut self, name: &str) -> Option<Field<'_>> {
        let Self { channel, junctions, initial, .. } = self;
        let channel = matches!(name, "l" | "w" | "m").then(|| channel.field(name)).flatten();
        channel.or(junctions.field(name)).or(initial.field(name))
    }

    fn temperature(&mut self) -> &mut InstanceTemperature {
        &mut self.temperature
    }
}

/// The model of one element.
#[derive(Clone, Debug)]
struct Law {
    size: Size,
    /// From bulk to source and to drain.
    junctions: [Junction; 2],
    /// Conductance in series with drain and source in siemens, all in parallel.
    conductances: [f64; 2],
}

/// Everything at one bias, for one of the parallel transistors. Slopes are by
/// the controls.
struct Point {
    mode: Mode,
    /// Seen from the end that acts as the source.
    seen: [f64; 3],
    channel: Conduction,
    /// From drain to source.
    current: Dual<3>,
    /// From bulk to source and to drain.
    junctions: [Dual<3>; 2],
}

/// A BSIM1 or BSIM2 transistor.
#[derive(Clone, Debug)]
pub(super) struct Transistor {
    name: String,
    card: Written<Card>,
    instance: Instance,
    drain: Series,
    source: Series,
    channel_ends: [Unknown; 2],
    controls: Controls<3>,
    nodes: Star<3>,
    /// Threshold voltage of the last iteration.
    threshold: StateSlot,
    stored: [ChargeSlot; 3],
    law: Law,
}

impl Law {
    fn new(name: &str, card: &Card, instance: &Instance) -> SimResult<Self> {
        let Instance { channel, junctions: given, .. } = instance;
        let junction = |area: Option<f64>, perimeter: Option<f64>| {
            card.junction(area.unwrap_or(0.0), perimeter.unwrap_or(0.0))
        };
        let squares = [given.drain_squares, given.source_squares];
        Ok(Self {
            size: card.sized(name, channel.length, channel.width)?,
            junctions: [
                junction(given.source_area, given.source_perimeter),
                junction(given.drain_area, given.drain_perimeter),
            ],
            conductances: squares
                .map(|squares| card.conductance(squares.unwrap_or(1.0)) * channel.multiplier),
        })
    }

    fn has_series(&self) -> [bool; 2] {
        self.conductances.map(|siemens| siemens > 0.0)
    }
}

impl Junction {
    /// The current at `v` from the bulk: a resistor when it blocks.
    fn current(&self, v: f64, gmin: f64) -> Dual<1> {
        let [v] = Dual::variables([v]);
        let slope = self.saturation / THERMAL;
        let x = v.value / THERMAL;
        let own = if x <= 0.0 {
            v * slope
        } else {
            let growth = x.min(LARGEST).exp();
            let past = (x - LARGEST).max(0.0);
            v.chain(self.saturation * (growth * (1.0 + past) - 1.0), slope * growth)
        };
        own + v * gmin
    }

    fn charge(&self, v: f64) -> Dual<1> {
        let [v] = Dual::variables([v]);
        self.layers[0].charge(v) + self.layers[1].charge(v)
    }
}

impl Transistor {
    /// Builds a transistor. `terminals` are drain, gate, source and bulk.
    pub(super) fn new(
        spec: &ElementSpec,
        [drain, gate, source, bulk]: [Unknown; 4],
        card: Written<Card>,
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut instance = Instance::read(spec)?;
        instance.temperature.update(&spec.name, options)?;
        let law = Law::new(&spec.name, &card, &instance)?;
        let [has_drain, has_source] = law.has_series();
        let (drain_series, inner_drain) =
            Series::new(layout, &spec.name, "drain", drain, has_drain);
        let (source_series, inner_source) =
            Series::new(layout, &spec.name, "source", source, has_source);
        let channel_ends = [inner_drain, inner_source];
        let pairs = [[gate, inner_source], channel_ends, [bulk, inner_source]];
        Ok(Self {
            name: spec.name.clone(),
            instance,
            drain: drain_series,
            source: source_series,
            channel_ends,
            controls: Controls::new(layout, pairs, card.polarity),
            nodes: Star::new(layout, inner_source, [gate, inner_drain, bulk]),
            threshold: layout.state(),
            stored: std::array::from_fn(|_| layout.charge(&pairs)),
            law,
            card,
        })
    }

    /// The currents at these voltages.
    fn point(&self, at: [f64; 3], gmin: f64) -> Point {
        let (mode, seen) = Mode::of(at);
        let channel = self.law.size.equations.conduct(seen);
        let current = mode.by_source(channel.current);
        let volts = bulk_voltages(at);
        let junction = |end: usize| self.law.junctions[end].current(volts[end], gmin);
        Point {
            mode,
            seen,
            current: if mode == Mode::Forward { current } else { -current },
            junctions: from_bulk([junction(0), junction(1)]),
            channel,
        }
    }

    /// The charges at gate, drain and bulk. The source has the rest.
    fn charges(&self, at: [f64; 3], point: &Point) -> [Dual<3>; 3] {
        let mode = point.mode;
        let channel = self.law.size.equations.charges(point.seen);
        let drain = match mode {
            Mode::Forward => channel.drain,
            // The end that acts as the drain is the source.
            Mode::Reversed => channel.channel() - channel.drain,
        };
        let Charges { gate, bulk, .. } = channel;
        let [gate, bulk, drain] = [gate, bulk, drain].map(|charge| mode.by_source(charge));
        let [vgs, vds, vbs] = Dual::variables(at);
        let [to_source, to_drain, to_bulk] = self.law.size.overlaps;
        let over_drain = (vgs - vds) * to_drain;
        let over_bulk = (vgs - vbs) * to_bulk;
        let volts = bulk_voltages(at);
        let junction = |end: usize| self.law.junctions[end].charge(volts[end]);
        let [source_side, drain_side] = from_bulk([junction(0), junction(1)]);
        [
            gate + vgs * to_source + over_drain + over_bulk,
            drain - over_drain - drain_side,
            bulk - over_bulk + source_side + drain_side,
        ]
    }

    /// The currents at the voltages of the solver.
    fn operating_point(&self, cx: &EvalContext<'_>) -> ([f64; 3], Point) {
        let at = self.controls.voltages(cx);
        (at, self.point(at, cx.gmin))
    }
}

impl DeviceModel for Transistor {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.instance.temperature.update(&self.name, options)
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let (initial, polarity) = (&self.instance.initial, self.controls.polarity);
        let critical = self.law.junctions.map(|junction| {
            THERMAL * (THERMAL / (std::f64::consts::SQRT_2 * junction.saturation)).ln()
        });
        let bias = self.controls.bias(
            cx,
            out,
            initial.start(polarity, self.law.size.threshold),
            |new| initial.over(polarity, new),
            |new, old| {
                let threshold = cx.state[self.threshold.index()];
                limit::transistor(new, old, threshold, THERMAL, critical)
            },
        );
        let point = self.point(bias.at, cx.gmin);
        out.save(self.threshold, point.channel.threshold.value);
        let m = self.instance.channel.multiplier;
        let mut currents = Totals::new(&bias.offset);
        currents.add_to_centre(DRAIN, point.current * m);
        currents.add_to_centre(BULK, point.junctions[0] * m);
        currents.add_between(BULK, DRAIN, point.junctions[1] * m);
        self.nodes.currents(out, polarity, &currents);
        self.drain.stamp(cx, out, self.law.conductances[0]);
        self.source.stamp(cx, out, self.law.conductances[1]);
        if cx.at_rest {
            return;
        }
        let stored = self.charges(bias.at, &point).map(|charge| charge * m);
        let mut charges = Totals::new(&bias.offset);
        for (node, charge) in stored.into_iter().enumerate() {
            charges.add_to_centre(node, charge);
        }
        self.nodes.charges(out, polarity, &charges);
        report(out, polarity, &self.stored, &stored);
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        let (at, point) = self.operating_point(cx);
        let m = self.instance.channel.multiplier;
        let mut list = NoiseList::new(&self.name, out);
        let thermal = self.instance.temperature.thermal_noise();
        let ends = [("thermal_rd", &self.drain), ("thermal_rs", &self.source)];
        for ((mechanism, series), siemens) in ends.into_iter().zip(self.law.conductances) {
            if let Some(ends) = series.ends() {
                list.white(mechanism, ends, thermal * siemens);
            }
        }
        let gm = point.channel.current.slope[GATE].abs();
        list.white("thermal_channel", self.channel_ends, thermal * 2.0 / 3.0 * gm * m);
        let [factor, exponent] = self.card.flicker;
        // As in the original, the current of the junction at the drain counts.
        let current = (point.current.value - point.junctions[1].value).abs();
        let density = factor * current.powf(exponent) / self.law.size.flicker_area;
        list.flicker(self.channel_ends, at[DRAIN], m * density, 1.0);
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let mut next = self.clone();
        let model = self.card.model;
        if !next.instance.set(&self.name, name, value)?
            && !next.card.change(name, value, |card| Card::read(&self.name, card, model))?
        {
            return Ok(false);
        }
        next.law = Law::new(&self.name, &next.card, &next.instance)?;
        same_nodes(&self.name, name, self.law.has_series() == next.law.has_series())?;
        *self = next;
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        let mut list = self.instance.tunables(&[]);
        list.retain(|tunable| tunable.name != "temp");
        list.extend(self.card.tunables());
        list
    }

    /// Voltages, currents and charges have the sign of an n-channel device.
    /// `id` is the current of the channel alone, seen from the end that acts as
    /// the source.
    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let (at, point) = self.operating_point(cx);
        let m = self.instance.channel.multiplier;
        let ([vgs, vds, vbs], [ibs, ibd]) = (at, point.junctions);
        let [gm, gds, gmbs] = point.channel.current.slope;
        let charge = |node: usize| Some(m * self.charges(at, &point)[node].value);
        match name {
            "vgs" => Some(vgs),
            "vds" => Some(vds),
            "vbs" => Some(vbs),
            "vbd" => Some(vbs - vds),
            "vth" | "von" => Some(point.channel.threshold.value),
            "vdsat" => Some(point.channel.saturation.value),
            "id" => Some(m * point.channel.current.value),
            "ibs" => Some(m * ibs.value),
            "ibd" => Some(m * ibd.value),
            "gm" => Some(m * gm),
            "gds" => Some(m * gds),
            "gmb" | "gmbs" => Some(m * gmbs),
            "gbs" => Some(m * ibs.slope[BULK]),
            "gbd" => Some(m * ibd.slope[BULK]),
            "qg" => charge(GATE),
            "qd" => charge(DRAIN),
            "qb" => charge(BULK),
            _ => self.instance.get(name),
        }
    }
}
