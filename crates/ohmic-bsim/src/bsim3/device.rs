//! One BSIM3 transistor in a circuit.
//!
//! How the parts add up at the terminals is derived from `b3ld.c` of BSIM3 3.0 to 3.3.0
//! of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use std::sync::Arc;

use ohmic_base::{SimResult, StateSlot, Unknown};
use ohmic_device::{
    ChargeSlot, DeviceModel, ElementSpec, EvalContext, Layout, NoiseSource, Options, Record, Sink,
    Stamps, Tunable,
};
use ohmic_models::kit::{
    Controls, Dual, NoiseList, Series, Star, Totals, Written, report, same_nodes,
};
use ohmic_models::limit;

use super::card::Card;
use super::channel::Channel;
use super::charge::{channel_charges, overlap_charge};
use super::checks;
use super::delay::{Filling, Filter, MissingCharge, Nodes};
use super::diffusion::regions;
use super::instance::Instance;
use super::junction::Junction;
use super::noise::Source;
use super::size::Size;
use crate::common::{
    Adjustable, Alike, BULK, Charges, DRAIN, GATE, Mode, Notes, bulk_voltages, from_bulk,
    from_drain,
};
use crate::version::{Bsim3, Version};

/// `kT/q` at 27 °C, and the voltage of a small junction above which its steps
/// are limited, in volts.
const THERMAL: f64 = 0.025_864_186;
const CRITICAL: f64 = 0.614_4;

/// The model of one element at its temperature.
#[derive(Clone, Debug)]
pub(super) struct Law {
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
    channel: Channel,
    /// From drain to source, and from the acting drain to the bulk.
    current: Dual<3>,
    substrate: Dual<3>,
    /// From bulk to source and to drain.
    junctions: [Dual<3>; 2],
}

/// Charges at the nodes, in the order of the controls. The source has the rest.
struct Stored {
    /// Of the channel alone, seen from the end that acts as the source.
    channel: Charges,
    /// The part of the channel in `nodes`: at gate, drain and bulk.
    of_channel: [Dual<3>; 3],
    nodes: [Dual<3>; 3],
    /// Of the junctions from bulk to source and to drain.
    junctions: [Dual<3>; 2],
}

/// A BSIM3 transistor.
#[derive(Clone, Debug)]
pub(super) struct Transistor {
    name: String,
    card: Written<Card>,
    /// Shared with transistors that are equal, as the law is.
    instance: Arc<Instance>,
    drain: Series,
    source: Series,
    channel_ends: [Unknown; 2],
    controls: Controls<3>,
    nodes: Star<3>,
    /// Threshold voltage of the last iteration.
    threshold: StateSlot,
    stored: [ChargeSlot; 3],
    missing: Option<MissingCharge>,
    filter: Option<Filter>,
    law: Arc<Law>,
}

impl Law {
    fn new(name: &str, card: &Card, instance: &Instance) -> SimResult<Self> {
        let heating = instance.temperature.heating(name, card.nominal)?;
        let size = Size::new(name, card, &instance.channel, heating)?;
        let [drain, source] = regions(card, instance, size.width);
        let siemens = |ohms: f64| if ohms > 0.0 { instance.channel.multiplier / ohms } else { 0.0 };
        Ok(Self {
            size,
            junctions: [source, drain].map(|region| {
                Junction::new(&card.junctions, card.diffusion.method, &region, heating)
            }),
            conductances: [drain, source].map(|region| siemens(region.resistance)),
        })
    }

    fn has_series(&self) -> [bool; 2] {
        self.conductances.map(|siemens| siemens > 0.0)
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
        alike: &mut Alike<Instance, Law>,
    ) -> SimResult<Self> {
        let mut instance = Instance::read(spec)?;
        instance.temperature.update(&spec.name, options)?;
        let size = [instance.channel.length, instance.channel.width];
        let make = |instance: &Instance, _: &mut Notes| Law::new(&spec.name, &card, instance);
        let (instance, law) = alike.get(&*card, size, instance, &mut Notes::default(), make)?;
        let [has_drain, has_source] = law.has_series();
        let (drain_series, inner_drain) =
            Series::new(layout, &spec.name, "drain", drain, has_drain);
        let (source_series, inner_source) =
            Series::new(layout, &spec.name, "source", source, has_source);
        let channel_ends = [inner_drain, inner_source];
        let pairs = [[gate, inner_source], channel_ends, [bulk, inner_source]];
        let nodes = Nodes { drain: inner_drain, gate, source: inner_source, bulk };
        let transient_nqs = instance.transient_nqs.unwrap_or(card.transient_nqs);
        let small_signal_nqs = instance.small_signal_nqs.unwrap_or(card.small_signal_nqs);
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
            missing: (transient_nqs == 1).then(|| MissingCharge::new(layout, &spec.name, nodes)),
            filter: (small_signal_nqs == 1).then(|| Filter::new(layout, &spec.name, nodes)),
            law,
            card,
        })
    }

    /// Notes values of the card that are replaced for this size.
    pub(super) fn notes(&self) -> SimResult<Notes> {
        let mut notes = Notes::default();
        self.card.junctions.limited(&mut notes);
        if self.card.thorough {
            let heating = self.instance.temperature.heating(&self.name, self.card.nominal)?;
            let size = Size::as_given(&self.name, &self.card, &self.instance.channel, heating)?;
            for correction in checks::corrections(&self.card, &size) {
                notes.add(correction.parameter, correction.message);
            }
        }
        Ok(notes)
    }

    fn refresh(&mut self) -> SimResult<()> {
        self.law = Arc::new(Law::new(&self.name, &self.card, &self.instance)?);
        Ok(())
    }

    /// The currents at these voltages.
    fn point(&self, at: [f64; 3], gmin: f64) -> Point {
        let (mode, seen) = Mode::of(at);
        let channel = Channel::new(&self.card, &self.law.size, seen);
        let current = mode.by_source(channel.current);
        let volts = bulk_voltages(at);
        let junction = |end: usize| self.law.junctions[end].current(volts[end], gmin);
        Point {
            mode,
            current: if mode == Mode::Forward { current } else { -current },
            substrate: mode.by_source(channel.substrate),
            junctions: from_bulk([junction(0), junction(1)]),
            channel,
        }
    }

    /// The charges at these voltages.
    fn charges(&self, at: [f64; 3], point: &Point) -> Stored {
        let (card, size) = (&*self.card, &self.law.size);
        let channel = channel_charges(card, size, &point.channel, at[DRAIN].abs());
        let drain = match point.mode {
            Mode::Forward => channel.drain,
            // The end that acts as the drain is the source.
            Mode::Reversed => channel.channel() - channel.drain,
        };
        let [gate, bulk, drain] =
            [channel.gate, channel.bulk, drain].map(|charge| point.mode.by_source(charge));
        let [vgs, vds, vbs] = at;
        let [to_source, to_drain, to_bulk] = size.overlaps;
        let over = |constant, lightly_doped: f64, volts| {
            let lightly_doped = lightly_doped * size.charge_width;
            let [volts] = Dual::variables([volts]);
            overlap_charge(card.charge_law, constant, lightly_doped, size.p.ckappa, volts)
        };
        let over_source = over(to_source, size.p.cgsl, vgs).lift::<3>([GATE]);
        let over_drain = from_drain(over(to_drain, size.p.cgdl, vgs - vds), GATE);
        let over_bulk = Dual { value: to_bulk * (vgs - vbs), slope: [to_bulk, 0.0, -to_bulk] };
        let volts = bulk_voltages(at);
        let junction = |end: usize| self.law.junctions[end].charge(volts[end]);
        let junctions = from_bulk([junction(0), junction(1)]);
        Stored {
            channel,
            of_channel: [gate, drain, bulk],
            nodes: [
                gate + over_source + over_drain + over_bulk,
                drain - over_drain - junctions[1],
                bulk - over_bulk + junctions[0] + junctions[1],
            ],
            junctions,
        }
    }

    /// The currents at the voltages of the solver.
    fn operating_point(&self, cx: &EvalContext<'_>) -> ([f64; 3], Point) {
        let at = self.controls.voltages(cx);
        (at, self.point(at, cx.gmin))
    }

    /// Reads a changed card. Its version must stay.
    fn read_card(&self, card: &ohmic_device::ModelCard) -> SimResult<Card> {
        let release = match Version::of(&self.name, card)? {
            Version::Bsim3(release) => release,
            _ => Bsim3::V3_3,
        };
        Card::read(&self.name, card, release)
    }
}

impl Transistor {
    /// Evaluates the equations.
    fn contribute(&self, cx: &EvalContext<'_>, out: &mut impl Sink) {
        let (initial, polarity) = (&self.instance.initial, self.controls.polarity);
        let bias = self.controls.bias(
            cx,
            out,
            initial.start(polarity, self.law.size.threshold),
            |new| initial.over(polarity, new),
            |new, old| {
                let threshold = cx.state[self.threshold.index()];
                limit::transistor(new, old, threshold, THERMAL, [CRITICAL; 2])
            },
        );
        let point = self.point(bias.at, cx.gmin);
        out.save(self.threshold, point.channel.threshold.value);
        let m = self.instance.channel.multiplier;
        let mut currents = Totals::new(&bias.offset);
        currents.add_to_centre(DRAIN, point.current * m);
        currents.add_to_centre(BULK, point.junctions[0] * m);
        currents.add_between(BULK, DRAIN, point.junctions[1] * m);
        if point.substrate.value != 0.0 {
            // It leaves the end that acts as the drain, and before 3.2 the other one.
            let is_from_drain = (point.mode == Mode::Forward) == (self.card.release >= Bsim3::V3_2);
            if is_from_drain {
                currents.add_between(DRAIN, BULK, point.substrate * m);
            } else {
                currents.add_from_centre(BULK, point.substrate * m);
            }
        }
        self.nodes.currents(out, polarity, &currents);
        self.drain.stamp(cx, out, self.law.conductances[0]);
        self.source.stamp(cx, out, self.law.conductances[1]);
        if cx.at_rest {
            if let Some(missing) = &self.missing {
                missing.rest(cx, out, polarity, &self.law.size, m);
            }
            if let Some(filter) = &self.filter {
                filter.rest(cx, out, polarity, &self.law.size, m);
            }
            return;
        }
        let mut stored = self.charges(bias.at, &point);
        self.delay(cx, out, bias.offset, &point, &mut stored);
        let stored = stored.nodes.map(|charge| charge * m);
        let mut charges = Totals::new(&bias.offset);
        for (node, charge) in stored.into_iter().enumerate() {
            charges.add_to_centre(node, charge);
        }
        self.nodes.charges(out, polarity, &charges);
        report(out, polarity, &self.stored, &stored);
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

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        let (at, point) = self.operating_point(cx);
        let (_, [gate, drain, _]) = Mode::of(at);
        let charges = channel_charges(&self.card, &self.law.size, &point.channel, drain);
        let kelvin = self.instance.temperature.kelvin();
        let noise = Source {
            card: &self.card,
            size: &self.law.size,
            channel: &point.channel,
            gate,
            drain,
            inversion: charges.channel().value.abs(),
            kelvin,
        }
        .noise();
        let m = self.instance.channel.multiplier;
        let mut list = NoiseList::new(&self.name, out);
        let thermal = self.instance.temperature.thermal_noise();
        let ends = [("thermal_rd", &self.drain), ("thermal_rs", &self.source)];
        for ((mechanism, series), siemens) in ends.into_iter().zip(self.law.conductances) {
            if let Some(ends) = series.ends() {
                list.white(mechanism, ends, thermal * siemens);
            }
        }
        list.white("thermal_channel", self.channel_ends, m * noise.thermal);
        list.flicker(self.channel_ends, at[1], m * noise.flicker, noise.exponent);
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let mut next = self.clone();
        if !Arc::make_mut(&mut next.instance).set(&self.name, name, value)?
            && !next.card.change(name, value, |card| self.read_card(card))?
        {
            return Ok(false);
        }
        next.instance.channel.check_bin(&self.name, self.card.card(), 1.0)?;
        next.refresh()?;
        same_nodes(&self.name, name, self.law.has_series() == next.law.has_series())?;
        *self = next;
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        let mut list = self.instance.tunables(&[]);
        list.extend(self.card.tunables());
        list
    }

    /// Voltages, currents and charges have the sign of an n-channel device,
    /// and what belongs to the channel is seen from the end that acts as the
    /// source. `id` is the current of the channel alone. ngspice has the same.
    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        if let Some(value) = self.instance.get(name) {
            return Some(value);
        }
        let (at, point) = self.operating_point(cx);
        let m = self.instance.channel.multiplier;
        let ([vgs, vds, vbs], [ibs, ibd]) = (at, point.junctions);
        let [gm, gds, gmbs] = point.channel.current.slope;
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
            "isub" => Some(m * point.channel.substrate.value),
            "gm" => Some(m * gm),
            "gds" => Some(m * gds),
            "gmb" | "gmbs" => Some(m * gmbs),
            "gbs" => Some(m * ibs.slope[BULK]),
            "gbd" => Some(m * ibd.slope[BULK]),
            _ => self.stored(name, at, &point).map(|value| m * value),
        }
    }
}

impl Transistor {
    /// Adds what a channel does that fills slowly, and removes from `stored`
    /// the charge of a channel that fills at once.
    fn delay(
        &self,
        cx: &EvalContext<'_>,
        out: &mut impl Sink,
        offset: [f64; 3],
        point: &Point,
        stored: &mut Stored,
    ) {
        if self.missing.is_none() && self.filter.is_none() {
            return;
        }
        let [gate, drain, bulk] = stored.of_channel;
        let filling = Filling {
            polarity: self.controls.polarity,
            offset,
            size: &self.law.size,
            multiplier: self.instance.channel.multiplier,
            partition: self.card.partition,
            is_forward: point.mode == Mode::Forward,
            current: point.current,
            drain,
            source: -(gate + bulk + drain),
        };
        if let Some(filter) = &self.filter {
            if cx.small_signal {
                filter.stamp(cx, out, &filling);
            } else {
                filter.rest(cx, out, filling.polarity, filling.size, filling.multiplier);
            }
        }
        match &self.missing {
            // The filter takes its place.
            Some(missing) if cx.small_signal && self.filter.is_some() => {
                missing.rest(cx, out, filling.polarity, filling.size, filling.multiplier);
            }
            Some(missing) => {
                missing.stamp(cx, out, &filling);
                for (node, channel) in stored.nodes.iter_mut().zip(stored.of_channel) {
                    *node = *node - channel;
                }
            }
            None => {}
        }
    }

    /// A charge or a capacitance of one of the parallel transistors by name.
    fn stored(&self, name: &str, at: [f64; 3], point: &Point) -> Option<f64> {
        let stored = self.charges(at, point);
        let Charges { gate, bulk, drain } = stored.channel;
        let by_source = |charge: Dual<3>| -charge.slope.iter().sum::<f64>();
        Some(match name {
            "qg" => stored.nodes[GATE].value,
            "qd" => stored.nodes[DRAIN].value,
            "qb" => stored.nodes[BULK].value,
            "cgg" => gate.slope[GATE],
            "cgd" => gate.slope[DRAIN],
            "cgs" => by_source(gate),
            "cdg" => drain.slope[GATE],
            "cdd" => drain.slope[DRAIN],
            "cds" => by_source(drain),
            "cbg" => bulk.slope[GATE],
            "cbd" => bulk.slope[DRAIN],
            "cbs" => by_source(bulk),
            "capbs" => stored.junctions[0].slope[BULK],
            "capbd" => stored.junctions[1].slope[BULK],
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bsim3::Builder;
    use crate::common::transistors;
    use crate::version::Bsim3;

    #[test]
    fn equal_transistors_share_their_laws() {
        let (mut layout, specs) = transistors(49.0);
        let (mut builder, options) = (Builder::default(), Options::default());
        for spec in &specs {
            builder.add(spec, Bsim3::V3_3, &options, &mut layout, &mut Vec::new()).unwrap();
        }
        let mut all = builder.transistors;
        for one in &mut all {
            // As a batch does, which knows the temperature last.
            one.set_temperature(&options).unwrap();
        }
        let is_same = |a: usize, b: usize| Arc::ptr_eq(&all[a].law, &all[b].law);
        assert_eq!([is_same(0, 1), is_same(0, 2)], [true, false]);
        assert!(all[0].set_parameter("w", 3e-6).unwrap());
        assert_eq!([all[0].instance.channel.width, all[1].instance.channel.width], [3e-6, 1e-6]);
        // Kilobytes if every transistor has laws of its own.
        assert!(size_of::<Transistor>() <= 1200);
    }
}
