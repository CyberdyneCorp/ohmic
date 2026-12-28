//! Field-effect transistors on compound semiconductors with a unified charge control,
//! by M. Shur, T. A. Fjeldly, T. Ytterdal and K. Lee: the MESFET of the levels 2 to 4
//! and the HFET of the levels 5 and 6.
//!
//! One equation describes the electrons under the gate below and above threshold, and
//! the current and the capacitances follow from them. [`mesa`] and [`hfet`] name the
//! publications and hold the equations; this module is the device around them. The
//! capacitances are not the derivatives of a charge, so the charge adds up from one
//! time point to the next, as in the model of Meyer. The authors describe no noise.
//!
//! When the drain is below the source, they exchange their roles.

mod hfet;
mod mesa;
mod shape;
mod stack;

use num_complex::Complex64;
use ohmic_base::{MatrixSlot, SimResult, StateSlot, Unknown};
use ohmic_device::{
    ChargeSlot, DeviceModel, ElementSpec, EvalContext, GateChargeModel, Layout, ModelCard, Options,
    Stamps, Tunable,
};

use crate::dual::Dual;
use crate::limit;
use crate::params::{Reader, above_zero, device_error};
use crate::physics::{CELSIUS, REFERENCE};
use crate::stamp::{Conductance, Controls, Flow, Series, report};
use crate::star::{Star, Totals};
use crate::tune::{Written, multiplier, same_nodes};
use hfet::{HfetCard, HfetLaw};
use mesa::{MesaCard, MesaLaw};

/// Kinds of model cards for `z` elements with these models.
pub(crate) const KINDS: [&str; 4] = hfet::KINDS;

/// Positions of the nodes around the gate, and of the voltages from the gate to them:
/// the ends of the channel, and the far ends of the capacitances.
const SOURCE: usize = 0;
const DRAIN: usize = 1;
const GROUND: usize = 2;
const SOURCE_PLATE: usize = 3;

/// A quantity with its derivatives by the voltages from the gate to source, drain and
/// ground. Only a gate beside the transistor makes the last one matter.
type Value = Dual<3>;

/// Parts of the way along which [`Unified::conserved`] adds up a charge, and the places
/// and weights of Gauss and Legendre in each.
const PANELS: u32 = 5;
const GAUSS: [(f64, f64); 4] = [
    (0.069_431_844_202_973_71, 0.173_927_422_568_726_93),
    (0.330_009_478_207_571_9, 0.326_072_577_431_273_1),
    (0.669_990_521_792_428_1, 0.326_072_577_431_273_1),
    (0.930_568_155_797_026_3, 0.173_927_422_568_726_93),
];

/// Whether a card selects one of these models.
pub(crate) fn is_unified(card: &ModelCard) -> bool {
    card.kind.ends_with("hfet") || card.params.number("level").is_some_and(|level| level != 1.0)
}

/// Why a parameter of the card has no effect.
pub(crate) fn why_ignored(card: &ModelCard, name: &str) -> Option<&'static str> {
    if is_hfet(card) { hfet::why_ignored(card, name) } else { mesa::why_ignored(card, name) }
}

/// ngspice also takes `nmf` with the level of an HFET.
fn is_hfet(card: &ModelCard) -> bool {
    card.kind.ends_with("hfet") || card.params.number("level").is_some_and(|level| level > 4.0)
}

/// A parsed model card.
#[derive(Debug)]
pub(crate) enum UnifiedCard {
    Mesa(Box<MesaCard>),
    Hfet(Box<HfetCard>),
}

impl UnifiedCard {
    /// Reads a model card for `instance`.
    pub(crate) fn read(instance: &str, card: &ModelCard) -> SimResult<Self> {
        if is_hfet(card) {
            return Ok(Self::Hfet(Box::new(HfetCard::read(instance, card)?)));
        }
        Ok(Self::Mesa(Box::new(MesaCard::read(instance, card)?)))
    }

    fn polarity(&self) -> f64 {
        match self {
            Self::Mesa(card) => card.polarity,
            Self::Hfet(card) => card.polarity,
        }
    }

    fn resistances(&self) -> &Resistances {
        match self {
            Self::Mesa(card) => &card.resistances,
            Self::Hfet(card) => &card.resistances,
        }
    }

    fn at(&self, name: &str, size: Size, warmth: &Warmth) -> SimResult<Law> {
        let ends = warmth.ends();
        if ends.iter().chain([&warmth.nominal]).any(|kelvin| !(*kelvin > 0.0 && kelvin.is_finite()))
        {
            return Err(device_error(name, "the temperature must be above absolute zero"));
        }
        Ok(match self {
            Self::Mesa(card) => Law::Mesa(Box::new(card.at(name, size, ends, warmth.nominal)?)),
            Self::Hfet(card) => {
                Law::Hfet(Box::new(card.at(name, size, ends[SOURCE], warmth.nominal)?))
            }
        })
    }
}

/// The equations at the size and the temperature of an instance.
#[derive(Clone, Debug)]
enum Law {
    Mesa(Box<MesaLaw>),
    Hfet(Box<HfetLaw>),
}

impl Law {
    fn model(&self) -> &dyn Transistor {
        match self {
            Self::Mesa(law) => law.as_ref(),
            Self::Hfet(law) => law.as_ref(),
        }
    }

    /// Everything that depends on `vgs`, `vgd` and the voltage of the gate to ground, and the current that `fast` signals
    /// add.
    fn at(&self, at: [f64; 3]) -> (Operation, Value) {
        let voltages = Dual::variables(at);
        let [vgs, vgd, gate] = voltages;
        let source = gate - vgs;
        let model = self.model();
        let bias = if vgs.value >= vgd.value {
            model.forward([vgs, vgs - vgd, source])
        } else {
            let bias = model.forward([vgd, vgd - vgs, source]);
            let [near, far] = bias.capacitances;
            Bias { current: -bias.current, fast: -bias.fast, capacitances: [far, near], ..bias }
        };
        (model.operate(voltages, bias), bias.fast)
    }
}

/// What the equations of one model have to say.
trait Transistor {
    /// The channel at `vgs`, `vds >= 0` and the voltage of the source to ground.
    fn forward(&self, voltages: [Value; 3]) -> Bias;
    /// Completes `bias`, which has the signs of `vgs` and `vgd`, by the gate current.
    fn operate(&self, voltages: [Value; 3], bias: Bias) -> Operation;
    fn dispersion(&self) -> &Dispersion;
    fn resistances(&self) -> &Resistances;
    /// The capacitance between drain and source.
    fn drain_capacitance(&self) -> f64;
    /// Threshold, and the scale and the critical voltage of the gate current.
    fn limits(&self) -> [f64; 3];
}

/// The channel at a bias.
#[derive(Clone, Copy, Debug)]
struct Bias {
    /// From drain to source.
    current: Value,
    /// What fast signals add to it. Only the slopes count.
    fast: Value,
    /// Gate voltage above threshold.
    drive: Value,
    /// Drain voltage at which the current saturates.
    saturation: Value,
    /// From the gate to source and drain.
    capacitances: [Value; 2],
}

/// Everything at a bias.
#[derive(Clone, Copy, Debug)]
struct Operation {
    /// Current from drain to source.
    channel: Value,
    /// Currents from the gate to source and drain.
    gate: [Value; 2],
    capacitances: [Value; 2],
}

/// Length, width and multiplier of an instance.
#[derive(Clone, Copy, Debug)]
struct Size {
    length: f64,
    width: f64,
    multiplier: f64,
}

/// Resistances at the terminals, and in series with the two capacitances of the gate.
#[derive(Clone, Copy, Debug)]
struct Resistances {
    drain: f64,
    source: f64,
    gate: f64,
    plates: [f64; 2],
}

impl Resistances {
    fn read(r: &mut Reader<'_>) -> SimResult<Self> {
        Self::of_hfet(r, true)
    }

    /// The simple HFET only has those at the ends of the channel.
    fn of_hfet(r: &mut Reader<'_>, full: bool) -> SimResult<Self> {
        let (drain, source) = (r.magnitude(&["rd"], 0.0)?, r.magnitude(&["rs"], 0.0)?);
        if !full {
            return Ok(Self { drain, source, gate: 0.0, plates: [0.0; 2] });
        }
        Ok(Self {
            drain,
            source,
            gate: r.magnitude(&["rg"], 0.0)?,
            plates: [r.magnitude(&["ri"], 0.0)?, r.magnitude(&["rf"], 0.0)?],
        })
    }

    /// Those of an instance. `warming` holds the factors by the temperatures of the source
    /// and of the drain. The gate has that of the source.
    fn scaled(&self, warming: [f64; 2], multiplier: f64) -> Self {
        let [source, drain] = warming.map(|factor| factor / multiplier);
        let [near, far] = self.plates;
        Self {
            drain: self.drain * drain,
            source: self.source * source,
            gate: self.gate * source,
            plates: [near * source, far * drain],
        }
    }

    /// Which ones there are.
    fn present(&self) -> [bool; 5] {
        let [near, far] = self.plates;
        [self.drain, self.source, self.gate, near, far].map(|ohms| ohms > 0.0)
    }
}

/// The frequencies around which traps change the output conductance.
#[derive(Clone, Copy, Debug, Default)]
struct Dispersion {
    centre: f64,
    width: f64,
    /// `tf` in kelvin. Without one it is the temperature of the device.
    trap: Option<f64>,
}

impl Dispersion {
    fn read(r: &mut Reader<'_>, [centre, width]: [&'static str; 2]) -> SimResult<Self> {
        let trap = r.number(&["tf"])?.map(|celsius| celsius + CELSIUS);
        if trap.is_some_and(|kelvin| kelvin <= 0.0) {
            return Err(r.error("`tf` must be above absolute zero"));
        }
        Ok(Self { centre: r.magnitude(&[centre], 0.0)?, width: r.magnitude(&[width], 0.0)?, trap })
    }

    /// The frequencies at the temperature `kelvin`.
    fn at(&self, kelvin: f64) -> Self {
        let factor = (kelvin / self.trap.unwrap_or(kelvin)).exp();
        Self { centre: self.centre * factor, width: self.width * factor, ..*self }
    }

    /// The share of the change at a frequency, from zero to one.
    fn share(&self, frequency: f64) -> f64 {
        0.5 * (1.0 + ((frequency - self.centre) / self.width).tanh())
    }
}

/// `temp`, or `ts` and `td`, and `dtemp` of an instance, with those of the circuit.
#[derive(Clone, Copy, Debug)]
struct Warmth {
    /// Of source and drain, in kelvin.
    own: [Option<f64>; 2],
    offset: f64,
    ambient: f64,
    nominal: f64,
}

impl Warmth {
    fn read(reader: &mut Reader<'_>, hfet: bool) -> SimResult<Self> {
        let names: [&'static str; 2] = if hfet { ["temp", "temp"] } else { ["ts", "td"] };
        let mut own = [None; 2];
        for (kelvin, name) in own.iter_mut().zip(names) {
            *kelvin = reader.number(&[name])?.map(|celsius| celsius + CELSIUS);
        }
        let offset = reader.or(&["dtemp"], 0.0)?;
        Ok(Self { own, offset, ambient: REFERENCE, nominal: REFERENCE })
    }

    /// Temperatures of source and drain.
    fn ends(&self) -> [f64; 2] {
        self.own.map(|own| own.unwrap_or(self.ambient + self.offset))
    }
}

/// Fails unless the temperature has left `what` above zero.
fn check_above_zero(name: &str, what: &str, value: f64) -> SimResult<()> {
    if value > 0.0 && value.is_finite() {
        return Ok(());
    }
    Err(device_error(name, format!("{what} is not above zero at this temperature")))
}

/// A transistor.
#[derive(Clone, Debug)]
pub(crate) struct Unified {
    name: String,
    card: Written<UnifiedCard>,
    size: Size,
    off: bool,
    /// Initial `vds` and `vgs`.
    initial: [Option<f64>; 2],
    warmth: Warmth,
    drain: Series,
    source: Series,
    gate: Series,
    /// In series with the capacitances: a node of its own and the way to it.
    plates: [Option<Conductance>; 2],
    controls: Controls<5>,
    nodes: Star<5>,
    /// Between drain and source.
    across: Flow<3>,
    stored: [ChargeSlot; 2],
    charges: [StateSlot; 2],
    capacitances: [StateSlot; 2],
    gate_model: GateChargeModel,
    law: Law,
}

impl Unified {
    /// Builds a transistor. `terminals` are drain, gate and source.
    pub(crate) fn new(
        spec: &ElementSpec,
        [drain, gate, source]: [Unknown; 3],
        card: Written<UnifiedCard>,
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let size = Size {
            length: reader.positive(&["l"], 1e-6)?,
            width: reader.positive(&["w"], 2e-5)?,
            multiplier: reader.positive(&["m"], 1.0)?,
        };
        let off = reader.flag("off")?;
        let ic = reader.list("ic", 2)?;
        let initial = [
            reader.number(&["icvds"])?.or(ic.first().copied()),
            reader.number(&["icvgs"])?.or(ic.get(1).copied()),
        ];
        let warmth = Warmth::read(&mut reader, matches!(*card, UnifiedCard::Hfet(_)))?;
        reader.finish(&[])?;
        let mut series = |what, node, present| Series::new(layout, &spec.name, what, node, present);
        let [has_drain, has_source, has_gate, ..] = card.resistances().present();
        let (drain, inner_drain) = series("drain", drain, has_drain);
        let (source, inner_source) = series("source", source, has_source);
        let (gate, inner_gate) = series("gate", gate, has_gate);
        let ends = [inner_source, inner_drain];
        let mut plates = [None, None];
        let mut points = [inner_source, inner_drain, Unknown::GROUND, inner_source, inner_drain];
        for (at, what) in ["source_plate", "drain_plate"].into_iter().enumerate() {
            if card.resistances().plates[at] > 0.0 {
                points[SOURCE_PLATE + at] = layout.node_behind(&spec.name, what, ends[at]);
                let pair = [ends[at], points[SOURCE_PLATE + at]];
                plates[at] = Some(Conductance::new(layout, pair));
            }
        }
        let pairs = points.map(|point| [inner_gate, point]);
        Ok(Self {
            name: spec.name.clone(),
            law: card.at(&spec.name, size, &warmth)?,
            size,
            off,
            initial,
            warmth,
            drain,
            source,
            gate,
            controls: Controls::new(layout, pairs, card.polarity()),
            nodes: Star::reversed(layout, inner_gate, points),
            across: Flow::new(
                layout,
                [inner_drain, inner_source],
                &[pairs[SOURCE], pairs[DRAIN], pairs[GROUND]],
            ),
            stored: [0, 1].map(|at| {
                let plate = pairs[SOURCE_PLATE + at];
                layout.charge(&[plate, pairs[SOURCE], pairs[DRAIN], pairs[GROUND]])
            }),
            charges: std::array::from_fn(|_| layout.state()),
            capacitances: std::array::from_fn(|_| layout.state()),
            plates,
            gate_model: options.gate_charge,
            card,
        })
    }

    fn refresh(&mut self) -> SimResult<()> {
        self.law = self.card.at(&self.name, self.size, &self.warmth)?;
        Ok(())
    }

    /// Starting guess for the voltages from the gate.
    fn start(&self) -> [f64; 5] {
        match self.initial {
            [None, None] if self.off => [0.0; 5],
            [None, None] => {
                let gate = self.law.model().limits()[0] + 0.5;
                [gate, gate, 0.0, gate, gate]
            }
            _ => self.given([0.0; 5]),
        }
    }

    /// The voltages from the `ic` parameters, or from the nodes without them.
    fn given(&self, at: [f64; 5]) -> [f64; 5] {
        let [given_vds, given_vgs] = self.initial;
        if given_vds.is_none() && given_vgs.is_none() {
            return at;
        }
        let or = |given: Option<f64>, node| given.map_or(node, |v| self.controls.polarity * v);
        let vgs = or(given_vgs, at[SOURCE]);
        let vgd = vgs - or(given_vds, at[SOURCE] - at[DRAIN]);
        [vgs, vgd, at[GROUND], vgs, vgd]
    }

    fn limit(&self, new: [f64; 5], old: [f64; 5]) -> [f64; 5] {
        let [threshold, scale, critical] = self.law.model().limits();
        let mut limited = new;
        for end in [SOURCE, DRAIN] {
            let junction = limit::junction(new[end], old[end], scale, critical);
            limited[end] = limit::gate(junction, old[end], threshold);
            if self.plates[end].is_none() {
                limited[SOURCE_PLATE + end] = limited[end];
            }
        }
        limited
    }

    /// The charges as functions of the voltages alone, for [`GateChargeModel::Conserving`]:
    /// what the capacitances take up on a way from no voltage at all. The voltage of the
    /// gate to the middle of the channel rises first, then that between the ends. So the
    /// charge has a continuous slope where the ends exchange their roles.
    fn conserved(&self, at: [f64; 5]) -> [Dual<5>; 2] {
        let voltages = Dual::variables(at);
        let [near, far] = [voltages[SOURCE_PLATE], voltages[SOURCE_PLATE + 1]];
        let (middle, half) = ((near + far) * 0.5, (near - far) * 0.5);
        let mut charges = [Dual::constant(0.0); 2];
        for panel in 0..PANELS {
            for (place, weight) in GAUSS {
                let part = (f64::from(panel) + place) / f64::from(PANELS);
                let share = weight / f64::from(PANELS);
                let rising = self.capacitances_between(at, [0.5 * part, 0.5 * part], part);
                let opening =
                    self.capacitances_between(at, [0.5 + 0.5 * part, 0.5 - 0.5 * part], 1.0);
                for (end, step) in [half, -half].into_iter().enumerate() {
                    let more = rising[end] * middle + opening[end] * step;
                    charges[end] = charges[end] + more * share;
                }
            }
        }
        charges
    }

    /// The capacitances at a point on the way to `at`. There the voltage to each end is
    /// `own` times its last one and `other` times that of the other end.
    fn capacitances_between(
        &self,
        at: [f64; 5],
        [own, other]: [f64; 2],
        gate: f64,
    ) -> [Dual<5>; 2] {
        let [source, drain] = [at[SOURCE], at[DRAIN]];
        let voltages = [own * source + other * drain, own * drain + other * source];
        let (now, _) = self.law.at([voltages[SOURCE], voltages[DRAIN], gate * at[GROUND]]);
        now.capacitances.map(|here| {
            let [by_source, by_drain, by_gate] = here.slope;
            let slope = [
                own * by_source + other * by_drain,
                own * by_drain + other * by_source,
                gate * by_gate,
            ];
            Dual { slope, ..here }.lift([SOURCE, DRAIN, GROUND])
        })
    }

    /// The charges on the gate towards source and drain, at the plates of the
    /// capacitances.
    fn gate_charges(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        at: [f64; 5],
        capacitances: [Value; 2],
    ) -> [Dual<5>; 2] {
        if self.gate_model == GateChargeModel::Conserving {
            return self.conserved(at);
        }
        let voltages = Dual::variables(at);
        let before = self.controls.accepted(cx);
        std::array::from_fn(|end| {
            let voltage = voltages[SOURCE_PLATE + end];
            let now = capacitances[end].lift([SOURCE, DRAIN, GROUND]);
            let charge = if let (Some(accepted), Some(before)) = (cx.accepted, before) {
                let earlier = accepted[self.capacitances[end].index()];
                (now + earlier) * 0.5 * (voltage - before[SOURCE_PLATE + end])
                    + accepted[self.charges[end].index()]
            } else {
                // Small-signal analysis needs the capacitance as the only slope.
                voltage * now.value
            };
            out.save(self.capacitances[end], now.value);
            out.save(self.charges[end], charge.value);
            charge
        })
    }
}

impl DeviceModel for Unified {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.warmth.ambient = options.temperature;
        self.warmth.nominal = options.nominal_temperature;
        self.gate_model = options.gate_charge;
        self.refresh()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let bias = self.controls.bias(
            cx,
            out,
            self.start(),
            |new| self.given(new),
            |new, old| self.limit(new, old),
        );
        let polarity = self.controls.polarity;
        let (now, _) = self.law.at([bias.at[SOURCE], bias.at[DRAIN], bias.at[GROUND]]);
        let lift = |flow: Value| flow.lift::<5>([SOURCE, DRAIN, GROUND]);
        let leak = cx.gmin * self.size.multiplier;
        let mut currents = Totals::new(&bias.offset);
        currents.add_between(DRAIN, SOURCE, lift(now.channel));
        let voltages = Dual::variables(bias.at);
        for end in [SOURCE, DRAIN] {
            currents.add_from_centre(end, lift(now.gate[end]) + voltages[end] * leak);
        }
        self.nodes.currents(out, polarity, &currents);
        let ohms = *self.law.model().resistances();
        self.drain.stamp(cx, out, 1.0 / ohms.drain);
        self.source.stamp(cx, out, 1.0 / ohms.source);
        self.gate.stamp(cx, out, 1.0 / ohms.gate);
        for (plate, ohms) in self.plates.iter().zip(ohms.plates) {
            if let Some(plate) = plate {
                plate.stamp(cx, out, 1.0 / ohms);
            }
        }
        let gate = self.gate_charges(cx, out, bias.at, now.capacitances);
        let mut charges = Totals::new(&bias.offset);
        for (end, charge) in gate.into_iter().enumerate() {
            charges.add_from_centre(SOURCE_PLATE + end, charge);
        }
        self.nodes.charges(out, polarity, &charges);
        report(
            out,
            polarity,
            &self.stored,
            &gate.map(|charge| {
                let [by_source, by_drain, by_gate, near, far] = charge.slope;
                Dual { value: charge.value, slope: [near + far, by_source, by_drain, by_gate] }
            }),
        );
        let [vgs, vgd, _] = Dual::variables([bias.at[SOURCE], bias.at[DRAIN], 0.0]);
        let offset = [bias.offset[SOURCE], bias.offset[DRAIN], 0.0];
        let across = (vgs - vgd).linearised(&offset) * self.law.model().drain_capacitance();
        self.across.charge(out, polarity, across);
    }

    fn dispersion(&self, cx: &EvalContext<'_>, omega: f64, out: &mut Vec<(MatrixSlot, Complex64)>) {
        if omega == 0.0 || !self.is_dispersive(cx) {
            return;
        }
        let [vgs, vgd, gate, ..] = self.controls.voltages(cx);
        let (_, fast) = self.law.at([vgs, vgd, gate]);
        let share = self.law.model().dispersion().share(omega / std::f64::consts::TAU);
        self.across.slopes(&(fast * share).slope, |slot, slope| out.push((slot, slope.into())));
    }

    fn is_dispersive(&self, _cx: &EvalContext<'_>) -> bool {
        self.law.model().dispersion().width > 0.0
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let mut next = self.clone();
        let hfet = matches!(*self.card, UnifiedCard::Hfet(_));
        match name {
            "l" => next.size.length = above_zero(&self.name, name, value)?,
            "w" => next.size.width = above_zero(&self.name, name, value)?,
            "m" => next.size.multiplier = above_zero(&self.name, name, value)?,
            "dtemp" => next.warmth.offset = value,
            "temp" if hfet => next.warmth.own = [Some(value + CELSIUS); 2],
            "ts" if !hfet => next.warmth.own[SOURCE] = Some(value + CELSIUS),
            "td" if !hfet => next.warmth.own[DRAIN] = Some(value + CELSIUS),
            _ if next.card.change(name, value, |card| UnifiedCard::read(&self.name, card))? => {
                let present = |card: &UnifiedCard| card.resistances().present();
                same_nodes(&self.name, name, present(&self.card) == present(&next.card))?;
            }
            _ => return Ok(false),
        }
        next.refresh()?;
        *self = next;
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        let mut list = vec![
            Tunable::new("l", self.size.length),
            Tunable::new("w", self.size.width).principal(),
        ];
        list.extend(multiplier(self.size.multiplier));
        list.extend(self.card.tunables());
        list
    }

    /// Voltages and currents have the sign of an n-channel device, as in ngspice.
    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let [vgs, vgd, gate, ..] = self.controls.voltages(cx);
        let (now, _) = self.law.at([vgs, vgd, gate]);
        let vds = vgs - vgd;
        let [igs, igd] = now.gate;
        let drain = now.channel.value - igd.value;
        let gate = igs.value + igd.value;
        let [source_kelvin, drain_kelvin] = self.warmth.ends();
        match name {
            "vgs" => Some(vgs),
            "vgd" => Some(vgd),
            "vds" => Some(vds),
            "id" | "cd" => Some(drain),
            "ig" | "cg" => Some(gate),
            "is" | "cs" => Some(-drain - gate),
            "igs" => Some(igs.value),
            "igd" => Some(igd.value),
            "gm" => Some(now.channel.slope[0] + now.channel.slope[1]),
            "gds" => Some(-now.channel.slope[1]),
            "ggs" => Some(igs.slope[0]),
            "ggd" => Some(igd.slope[1]),
            "cgs" => Some(now.capacitances[SOURCE].value),
            "cgd" => Some(now.capacitances[DRAIN].value),
            "p" => Some(drain * vds + gate * vgs),
            "l" => Some(self.size.length),
            "w" => Some(self.size.width),
            "m" => Some(self.size.multiplier),
            "ts" | "temp" => Some(source_kelvin - CELSIUS),
            "td" => Some(drain_kelvin - CELSIUS),
            "icvds" => self.initial[0],
            "icvgs" => self.initial[1],
            _ => None,
        }
    }
}
