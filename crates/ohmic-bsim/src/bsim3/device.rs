//! One BSIM3 transistor in a circuit.
//!
//! How the parts add up at the terminals is derived from `b3ld.c` of BSIM3 3.3.0
//! of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_base::{SimResult, StateSlot, Unknown};
use ohmic_device::{
    BuildWarning, ChargeSlot, DeviceModel, ElementSpec, EvalContext, Layout, NoiseSource, Options,
    Stamps, Tunable,
};
use ohmic_models::kit::{
    CELSIUS, Controls, Dual, NoiseList, Series, Star, Totals, Written, above_zero, multiplier,
    not_negative, report, same_nodes,
};
use ohmic_models::limit;

use super::card::Card;
use super::channel::Channel;
use super::charge::{Charges, channel_charges, overlap_charge};
use super::checks;
use super::delay::{Filling, Filter, MissingCharge, Nodes};
use super::diffusion::regions;
use super::instance::Instance;
use super::junction::Junction;
use super::noise::Source;
use super::size::Size;
use crate::common::Mode;
use crate::version::{Bsim3, Version};

/// Positions of the nodes around the source, in the order of the controls
/// `vgs`, `vds` and `vbs`.
const GATE: usize = 0;
const DRAIN: usize = 1;
const BULK: usize = 2;

/// `kT/q` at 27 °C, and the voltage of a small junction above which its steps
/// are limited, in volts.
const THERMAL: f64 = 0.025_864_186;
const CRITICAL: f64 = 0.614_4;

/// The model of one element at its temperature.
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
    instance: Instance,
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
    law: Law,
}

impl Law {
    fn new(name: &str, card: &Card, instance: &Instance) -> SimResult<Self> {
        let heating = instance.temperature.heating(name, card.nominal)?;
        let size = Size::new(name, card, &instance.channel, heating)?;
        let [drain, source] = regions(card, instance, size.charge_width);
        let siemens = |ohms: f64| if ohms > 0.0 { instance.channel.multiplier / ohms } else { 0.0 };
        Ok(Self {
            size,
            junctions: [source, drain]
                .map(|region| Junction::new(&card.junctions, &region, heating)),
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
    ) -> SimResult<Self> {
        let mut instance = Instance::read(spec)?;
        instance.temperature.update(&spec.name, options)?;
        let law = Law::new(&spec.name, &card, &instance)?;
        let [has_drain, has_source] = law.has_series();
        let (drain, inner_drain) = Series::new(layout, &spec.name, "drain", drain, has_drain);
        let (source, inner_source) = Series::new(layout, &spec.name, "source", source, has_source);
        let channel_ends = [inner_drain, inner_source];
        let pairs = [[gate, inner_source], channel_ends, [bulk, inner_source]];
        let nodes = Nodes { drain: inner_drain, gate, source: inner_source, bulk };
        let transient_nqs = instance.transient_nqs.unwrap_or(card.transient_nqs);
        let small_signal_nqs = instance.small_signal_nqs.unwrap_or(card.small_signal_nqs);
        Ok(Self {
            name: spec.name.clone(),
            instance,
            drain,
            source,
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
    pub(super) fn note_corrections(
        &self,
        spec: &ElementSpec,
        warnings: &mut Vec<BuildWarning>,
    ) -> SimResult<()> {
        let heating = self.instance.temperature.heating(&self.name, self.card.nominal)?;
        let size = Size::as_given(&self.name, &self.card, &self.instance.channel, heating)?;
        warnings.extend(checks::corrections(&self.card, &size).into_iter().map(|correction| {
            BuildWarning {
                instance: spec.name.clone(),
                model: Some(self.card.card().name.clone()),
                parameter: correction.parameter.to_owned(),
                message: correction.message,
            }
        }));
        Ok(())
    }

    fn refresh(&mut self) -> SimResult<()> {
        self.law = Law::new(&self.name, &self.card, &self.instance)?;
        Ok(())
    }

    /// Starting guess for `vgs`, `vds` and `vbs`.
    fn start(&self) -> [f64; 3] {
        let initial = &self.instance.initial;
        match initial.voltages {
            [None, None, None] if initial.off => [0.0; 3],
            // Just conducting.
            [None, None, None] => [self.law.size.threshold + 0.1, 0.1, 0.0],
            _ => self.given([0.0; 3]),
        }
    }

    /// `vgs`, `vds` and `vbs` from the `ic` parameters, or from the nodes.
    fn given(&self, [vgs, vds, vbs]: [f64; 3]) -> [f64; 3] {
        let or = |given: Option<f64>, node| given.map_or(node, |v| self.controls.polarity * v);
        let [given_vds, given_vgs, given_vbs] = self.instance.initial.voltages;
        [or(given_vgs, vgs), or(given_vds, vds), or(given_vbs, vbs)]
    }

    /// The currents at these voltages.
    fn point(&self, at: [f64; 3], gmin: f64) -> Point {
        let (mode, seen) = Mode::of(at);
        let channel = Channel::new(&self.card, &self.law.size, seen);
        let current = mode.by_source(channel.current);
        let [source, drain] = &self.law.junctions;
        let [vbs, vbd] = bulk_voltages(at);
        Point {
            mode,
            current: if mode == Mode::Forward { current } else { -current },
            substrate: mode.by_source(channel.substrate),
            junctions: [
                on_bulk_source(source.current(vbs, gmin)),
                on_bulk_drain(drain.current(vbd, gmin)),
            ],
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
        let over_drain = over(to_drain, size.p.cgdl, vgs - vds);
        let over_drain = Dual {
            value: over_drain.value,
            slope: [over_drain.slope[0], -over_drain.slope[0], 0.0],
        };
        let over_bulk = Dual { value: to_bulk * (vgs - vbs), slope: [to_bulk, 0.0, -to_bulk] };
        let [source_law, drain_law] = &self.law.junctions;
        let [vbs, vbd] = bulk_voltages(at);
        let junctions =
            [on_bulk_source(source_law.charge(vbs)), on_bulk_drain(drain_law.charge(vbd))];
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
            Version::Bsim4(_) => Bsim3::V3_3,
        };
        Card::read(&self.name, card, release)
    }
}

/// Voltages from the bulk to source and drain.
fn bulk_voltages([_, vds, vbs]: [f64; 3]) -> [Dual<1>; 2] {
    [Dual::variables([vbs])[0], Dual::variables([vbs - vds])[0]]
}

fn on_bulk_source(flow: Dual<1>) -> Dual<3> {
    flow.lift::<3>([BULK])
}

fn on_bulk_drain(flow: Dual<1>) -> Dual<3> {
    Dual { value: flow.value, slope: [0.0, -flow.slope[0], flow.slope[0]] }
}

impl DeviceModel for Transistor {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.instance.temperature.update(&self.name, options)?;
        self.refresh()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let bias = self.controls.bias(
            cx,
            out,
            self.start(),
            |new| self.given(new),
            |new, old| {
                let threshold = cx.state[self.threshold.index()];
                limit::transistor(new, old, threshold, THERMAL, [CRITICAL; 2])
            },
        );
        let point = self.point(bias.at, cx.gmin);
        out.save(self.threshold, point.channel.threshold.value);
        let m = self.instance.channel.multiplier;
        let polarity = self.controls.polarity;
        let mut currents = Totals::new(&bias.offset);
        currents.add_to_centre(DRAIN, point.current * m);
        currents.add_to_centre(BULK, point.junctions[0] * m);
        currents.add_between(BULK, DRAIN, point.junctions[1] * m);
        if point.substrate.value != 0.0 {
            match point.mode {
                Mode::Forward => currents.add_between(DRAIN, BULK, point.substrate * m),
                Mode::Reversed => currents.add_from_centre(BULK, point.substrate * m),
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
            inversion: charges.inversion,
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
        list.flicker(self.channel_ends, m * noise.flicker, noise.exponent);
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let mut next = self.clone();
        if !next.set_size(name, value)?
            && !next.instance.temperature.set(name, value)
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
        let channel = &self.instance.channel;
        let mut list = vec![Tunable::new("w", channel.width), Tunable::new("l", channel.length)];
        list.extend(multiplier(channel.multiplier));
        let junctions = &self.instance.junctions;
        let given = [
            ("ad", junctions.drain_area),
            ("as", junctions.source_area),
            ("pd", junctions.drain_perimeter),
            ("ps", junctions.source_perimeter),
        ];
        let given = given.into_iter().filter_map(|(name, size)| Some((name, size?)));
        list.extend(
            given.filter(|(_, size)| *size != 0.0).map(|(name, size)| Tunable::new(name, size)),
        );
        list.push(Tunable::new("temp", self.instance.temperature.kelvin() - CELSIUS));
        list.extend(self.card.tunables());
        list
    }

    /// Voltages, currents and charges have the sign of an n-channel device,
    /// and what belongs to the channel is seen from the end that acts as the
    /// source, as in ngspice. `id`, `ig`, `is` and `ib` are the currents into
    /// the terminals.
    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let (at, point) = self.operating_point(cx);
        let m = self.instance.channel.multiplier;
        let ([vgs, vds, vbs], [ibs, ibd]) = (at, point.junctions);
        let [gm, gds, gmbs] = point.channel.current.slope;
        let is_forward = point.mode == Mode::Forward;
        let substrate = point.channel.substrate.value;
        let into_drain = if is_forward { substrate } else { 0.0 };
        match name {
            "vgs" => Some(vgs),
            "vds" => Some(vds),
            "vbs" => Some(vbs),
            "vbd" => Some(vbs - vds),
            "vth" | "von" => Some(point.channel.threshold.value),
            "vdsat" => Some(point.channel.saturation.value),
            "id" => Some(m * (point.current.value + into_drain - ibd.value)),
            "ig" => Some(0.0),
            "ib" => Some(m * (ibs.value + ibd.value - substrate)),
            "is" => Some(m * (substrate - into_drain - point.current.value - ibs.value)),
            "ibs" => Some(m * ibs.value),
            "ibd" => Some(m * ibd.value),
            "isub" => Some(m * substrate),
            "gm" => Some(m * gm),
            "gds" => Some(m * gds),
            "gmb" | "gmbs" => Some(m * gmbs),
            "gbs" => Some(m * ibs.slope[2]),
            "gbd" => Some(m * ibd.slope[2]),
            "temp" => Some(self.instance.temperature.kelvin() - CELSIUS),
            _ => self
                .stored(name, at, &point)
                .map(|value| m * value)
                .or_else(|| self.parameter(name)),
        }
    }
}

impl Transistor {
    /// Adds what a channel does that fills slowly, and removes from `stored`
    /// the charge of a channel that fills at once.
    fn delay(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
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
        let Charges { gate, bulk, drain, .. } = stored.channel;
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

    /// An instance parameter by name.
    fn parameter(&self, name: &str) -> Option<f64> {
        let Instance { channel, junctions, initial, .. } = &self.instance;
        let resistance = |siemens: f64| if siemens > 0.0 { 1.0 / siemens } else { 0.0 };
        match name {
            "w" => Some(channel.width),
            "l" => Some(channel.length),
            "m" => Some(channel.multiplier),
            "delvto" => Some(channel.threshold_shift),
            "mulu0" => Some(channel.mobility_factor),
            "ad" => Some(junctions.drain_area.unwrap_or(0.0)),
            "as" => Some(junctions.source_area.unwrap_or(0.0)),
            "pd" => Some(junctions.drain_perimeter.unwrap_or(0.0)),
            "ps" => Some(junctions.source_perimeter.unwrap_or(0.0)),
            "nrd" => junctions.drain_squares,
            "nrs" => junctions.source_squares,
            "rd" => Some(resistance(self.law.conductances[0])),
            "rs" => Some(resistance(self.law.conductances[1])),
            "icvds" => initial.voltages[0],
            "icvgs" => initial.voltages[1],
            "icvbs" => initial.voltages[2],
            _ => None,
        }
    }

    /// Changes a size or another parameter of the element. Returns false for
    /// any other name.
    fn set_size(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let element = &self.name;
        let Instance { channel, junctions, .. } = &mut self.instance;
        match name {
            "w" => channel.width = above_zero(element, name, value)?,
            "l" => channel.length = above_zero(element, name, value)?,
            "m" => channel.multiplier = above_zero(element, name, value)?,
            "delvto" => channel.threshold_shift = value,
            "mulu0" => channel.mobility_factor = value,
            "ad" => junctions.drain_area = Some(not_negative(element, name, value)?),
            "as" => junctions.source_area = Some(not_negative(element, name, value)?),
            "pd" => junctions.drain_perimeter = Some(not_negative(element, name, value)?),
            "ps" => junctions.source_perimeter = Some(not_negative(element, name, value)?),
            _ => return Ok(false),
        }
        Ok(true)
    }
}
