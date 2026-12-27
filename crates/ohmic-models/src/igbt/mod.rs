//! `Z` with a `.model` card of type `nigbt`: insulated-gate bipolar transistor.
//!
//! The physics-based model of A. R. Hefner, Jr.: a MOSFET that feeds the wide base
//! of a pnp transistor at high injection. Sources, all public:
//!
//! - *PSpice Reference Guide*, second online edition, 31 May 2000: the circuit,
//!   the parameters with their units and defaults, and most of the equations.
//! - A. R. Hefner and D. M. Diebolt, *An Experimentally Verified IGBT Model
//!   Implemented in the Saber Circuit Simulator*, IEEE Transactions on Power
//!   Electronics 9, 1994: what the guide leaves out. That is the base resistance,
//!   the voltage of the emitter junction, the multiplication and the generation.
//! - A. R. Hefner, *A Dynamic Electro-Thermal Model for the IGBT*, IEEE
//!   Transactions on Industry Applications 30, 1994: the silicon and the
//!   parameters over temperature. The guide says nothing about either.
//! - The help of `LTspice` for the parameters it adds.
//!
//! Where the sources leave something open:
//!
//! - The guide prints `Qeb²/QB` in the base current. By its units and the paper it
//!   is `Qeb²/QB²`.
//! - `cgs` counts for `area - agd`, the area of the body. With the defaults
//!   this gives the 0.6 nF of the paper, and `area` would give twice that.
//! - The guide describes `Ccer` as a capacitance that depends on the base charge.
//!   Here `Qcer = Qeb/3 ln(W0/W)`, whose derivative by the voltage is `Ccer`, so
//!   that charge is conserved. Its derivative by `Qeb` adds a current that
//!   the papers do not have.
//! - Holes drift through the collector only once the emitter junction has 0.1 V.
//!   The published equation starts at 0 V with a jump.
//! - The generated current starts at zero with a finite slope.
//! - The papers reduce the mobility by collisions between carriers and count the
//!   carriers in the depletion layer. The guide has no parameters for these, and
//!   neither effect is here.
//! - Neither source has noise, which is that of the resistance, the channel and
//!   the two currents of the bipolar transistor.
//! - Reverse blocking has no body diode, as in the sources.

mod card;
mod law;

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{
    DeviceModel, ElementSpec, EvalContext, Layout, NoiseSource, Options, Stamps, Tunable,
};

use card::Own;
pub(crate) use card::{IgbtCard, why_ignored};
use law::{Core, DRAIN, GATE, IgbtLaw, JUNCTION, RESISTANCE};

use crate::dual::Dual;
use crate::limit;
use crate::params::{Reader, above_zero};
use crate::physics::{CELSIUS, InstanceTemperature};
use crate::stamp::{Bias, Controls, Flow, NoiseList};
use crate::tune::{Written, multiplier};

/// The parameters that an element may give in place of its model.
const OWN: [&str; 5] = ["area", "wb", "agd", "kp", "tau"];

/// The paths between the nodes. `base` is also the drain of the MOSFET, and
/// `emitter` the inner end of the base resistance.
#[derive(Clone, Debug)]
struct Wiring {
    channel: Flow<4>,
    collector: Flow<4>,
    base: Flow<4>,
    resistance: Flow<4>,
    gate_source: Flow<4>,
    drain_gate: Flow<4>,
    drain_source: Flow<4>,
    stored: Flow<4>,
    redistributed: Flow<4>,
    /// Ends of the channel, the bipolar transistor, its junction and the resistance.
    ends: [[Unknown; 2]; 4],
}

impl Wiring {
    fn new(
        layout: &mut dyn Layout,
        name: &str,
        [collector, gate, cathode]: [Unknown; 3],
    ) -> (Self, [[Unknown; 2]; 4]) {
        let emitter = layout.node_behind(name, "emitter", collector);
        let base = layout.node_behind(name, "base", collector);
        let mut controls = [[Unknown::GROUND; 2]; 4];
        controls[DRAIN] = [base, cathode];
        controls[GATE] = [gate, cathode];
        controls[JUNCTION] = [emitter, base];
        controls[RESISTANCE] = [collector, emitter];
        let ends = [controls[DRAIN], [emitter, cathode], controls[JUNCTION], controls[RESISTANCE]];
        let mut charge = |ends| Flow::storing(layout, ends, &controls);
        let gate_source = charge([gate, cathode]);
        let drain_gate = charge([base, gate]);
        let drain_source = charge([base, cathode]);
        let stored = charge([emitter, base]);
        let redistributed = charge([emitter, cathode]);
        let mut flow = |ends| Flow::new(layout, ends, &controls);
        let wiring = Self {
            channel: flow(ends[0]),
            collector: flow(ends[1]),
            base: flow(ends[2]),
            resistance: flow(ends[3]),
            gate_source,
            drain_gate,
            drain_source,
            stored,
            redistributed,
            ends,
        };
        (wiring, controls)
    }
}

/// An IGBT.
#[derive(Clone, Debug)]
pub(crate) struct Igbt {
    name: String,
    card: Written<IgbtCard>,
    own: Own,
    multiplier: f64,
    off: bool,
    temperature: InstanceTemperature,
    wiring: Wiring,
    controls: Controls<4>,
    law: IgbtLaw,
}

impl Igbt {
    /// Builds a transistor. `terminals` are collector, gate and emitter.
    pub(crate) fn new(
        spec: &ElementSpec,
        terminals: [Unknown; 3],
        card: Written<IgbtCard>,
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let own = Own::read(&mut reader)?;
        let multiplier = reader.positive(&["m"], 1.0)?;
        let off = reader.flag("off")?;
        let mut temperature = InstanceTemperature::read(&mut reader)?;
        reader.finish(&[])?;
        temperature.update(&spec.name, options)?;
        let heating = temperature.heating(&spec.name, card.tnom)?;
        let law = card.at(&spec.name, &own, heating, multiplier)?;
        let (wiring, controls) = Wiring::new(layout, &spec.name, terminals);
        Ok(Self {
            name: spec.name.clone(),
            controls: Controls::new(layout, controls, 1.0),
            own,
            multiplier,
            off,
            temperature,
            wiring,
            law,
            card,
        })
    }

    fn refresh(&mut self) -> SimResult<()> {
        let heating = self.temperature.heating(&self.name, self.card.tnom)?;
        self.law = self.card.at(&self.name, &self.own, heating, self.multiplier)?;
        Ok(())
    }

    /// Starting guess for the controls: just conducting, unless it is `off`.
    fn start(&self) -> [f64; 4] {
        let mut start = [0.0; 4];
        if !self.off {
            start[GATE] = self.law.threshold;
        }
        start
    }

    /// Limits the step from the controls of the last iteration.
    fn limit(&self, new: [f64; 4], old: [f64; 4]) -> [f64; 4] {
        let law = &self.law;
        let mut limited = new;
        let ends = |at: [f64; 4]| [at[GATE], at[DRAIN]];
        [limited[GATE], limited[DRAIN]] = limit::channel(ends(new), ends(old), law.threshold);
        limited[JUNCTION] =
            limit::junction(new[JUNCTION], old[JUNCTION], law.thermal, law.critical());
        limited
    }

    /// The currents and charges at the voltages of the solver.
    fn operating_point(&self, cx: &EvalContext<'_>) -> ([f64; 4], Core) {
        let controls = self.controls.voltages(cx);
        (controls, self.law.at(controls))
    }

    fn stamp_currents(&self, out: &mut Stamps<'_>, core: &Core, bias: &Bias<4>, gmin: f64) {
        let wiring = &self.wiring;
        let controls = Dual::variables(bias.at);
        let leak = |place: usize| controls[place] * (gmin * self.multiplier);
        for (path, current) in [
            (&wiring.channel, core.channel + core.multiplied + leak(DRAIN)),
            (&wiring.collector, core.collector),
            (&wiring.base, core.base + leak(JUNCTION)),
            (&wiring.resistance, core.total),
        ] {
            path.current(out, 1.0, current.linearised(&bias.offset));
        }
    }

    fn stamp_charges(&self, out: &mut Stamps<'_>, core: &Core, bias: &Bias<4>) {
        let wiring = &self.wiring;
        for (path, charge) in [
            (&wiring.gate_source, core.gate_source),
            (&wiring.drain_gate, core.drain_gate),
            (&wiring.drain_source, core.drain_source + core.multiplied_charge),
            (&wiring.stored, core.stored),
            (&wiring.redistributed, core.redistributed),
        ] {
            path.charge(out, 1.0, charge.linearised(&bias.offset));
        }
    }
}

impl DeviceModel for Igbt {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.temperature.update(&self.name, options)?;
        self.refresh()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let bias =
            self.controls.bias(cx, out, self.start(), |new| new, |new, old| self.limit(new, old));
        let core = self.law.at(bias.at);
        self.stamp_currents(out, &core, &bias, cx.gmin);
        self.stamp_charges(out, &core, &bias);
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        let (_, core) = self.operating_point(cx);
        let thermal = self.temperature.thermal_noise();
        let [channel, collector, base, resistance] = self.wiring.ends;
        let mut list = NoiseList::new(&self.name, out);
        list.white("thermal_rb", resistance, thermal / core.resistance);
        let gm = core.channel.slope[GATE].abs();
        list.white("thermal_channel", channel, thermal * 2.0 / 3.0 * gm);
        list.shot("shot_collector", collector, core.collector.value);
        list.shot("shot_base", base, core.base.value);
        let each = (core.channel.value / self.multiplier).abs();
        let density = self.multiplier * self.card.flicker * each.powf(self.card.flicker_exponent);
        list.flicker(channel, core.channel.value, density, 1.0);
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let mut next = self.clone();
        if let Some(place) = next.own.place(name) {
            *place = Some(above_zero(&self.name, name, value)?);
        } else if name == "m" {
            next.multiplier = above_zero(&self.name, name, value)?;
        } else if !next.temperature.set(name, value)
            && !next.card.change(name, value, |card| IgbtCard::read(&self.name, card))?
        {
            return Ok(false);
        }
        next.refresh()?;
        *self = next;
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        // What only the card gives is listed with the card.
        let mut own = self.own;
        let mut list = Vec::new();
        for name in OWN {
            let is_given = own.place(name).is_some_and(|value| value.is_some());
            if is_given || self.card.card().params.get(name).is_none() {
                list.extend(self.size(name).map(|value| Tunable::new(name, value)));
            }
        }
        list.extend(multiplier(self.multiplier));
        list.push(Tunable::new("temp", self.temperature.kelvin() - CELSIUS));
        list.extend(self.card.tunables());
        list
    }

    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let (controls, core) = self.operating_point(cx);
        let [vds, vge, veb, drop] = controls;
        let vce = vds + veb + drop;
        match name {
            "vce" => Some(vce),
            "vge" => Some(vge),
            "vds" => Some(vds),
            "veb" => Some(veb),
            "ic" => Some(core.total.value),
            "ig" => Some(0.0),
            "ie" => Some(-core.total.value),
            "imos" => Some(core.channel.value),
            "icss" => Some(core.collector.value),
            "ibss" => Some(core.base.value),
            "imult" => Some(core.multiplied.value),
            "gm" => Some(core.channel.slope[GATE]),
            "rb" => Some(core.resistance),
            "qeb" => Some(core.stored.value),
            "cge" => Some(core.gate_source.slope[GATE]),
            "cgc" => Some(core.drain_gate.slope[DRAIN]),
            "cds" => Some(core.drain_source.slope[DRAIN]),
            "ccer" => Some(core.redistributed.slope[DRAIN]),
            "p" => Some(core.total.value * vce),
            "m" => Some(self.multiplier),
            "temp" => Some(self.temperature.kelvin() - CELSIUS),
            _ => self.size(name),
        }
    }
}

impl Igbt {
    /// The value of one of the parameters in [`OWN`].
    fn size(&self, name: &str) -> Option<f64> {
        let mut own = self.own;
        own.place(name)?.or_else(|| self.card.default_of(name))
    }
}
