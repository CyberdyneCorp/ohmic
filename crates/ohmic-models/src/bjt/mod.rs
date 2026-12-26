//! `Q`: bipolar transistor, level 1 (Gummel-Poon with the SPICE extensions).
//!
//! Differences from ngspice:
//!
//! - Excess phase (`ptf`) is a second-order Bessel filter on the forward
//!   transport current, formed by two internal unknowns. Every analysis then
//!   sees the same transistor. ngspice uses an ideal delay in AC analysis and an
//!   approximation of the same filter in transient analysis.
//! - The derivatives include the change of the base resistance with bias, which
//!   ngspice leaves out of its matrix. The solution is the same; small-signal
//!   results differ slightly when `rb` depends on current.
//! - Below `vbe = 0` the diffusion charge is still divided by the base charge.

mod card;
mod law;

use ohmic_base::{MatrixSlot, SimResult, Unknown};
use ohmic_device::{
    ChargeSlot, DeviceModel, ElementSpec, EvalContext, Layout, NoiseSource, Options, Stamps,
    Tunable,
};

pub(crate) use card::BjtCard;
use law::{Areas, BjtLaw, Core};

use crate::dual::Dual;
use crate::limit;
use crate::params::{Reader, above_zero};
use crate::physics::{CELSIUS, InstanceTemperature};
use crate::stamp::{Controls, Flow, NoiseList, Series, report};
use crate::star::{Star, Totals};
use crate::tune::{Written, multiplier, same_nodes};

/// Siemens between the amperes of the filtered current and the volts of its
/// unknown. It makes `vntol` on that unknown mean `abstol` amperes.
const PHASE_SCALE: f64 = 1e-6;

/// A filter that delays the forward transport current `i`.
///
/// Its two unknowns are `y`, the delayed current, and `z = τ dy/dt`, with
/// `y + τ dy/dt + (τ/3) dz/dt = i`: a second-order Bessel response.
#[derive(Clone, Debug)]
struct ExcessPhase {
    unknowns: [Unknown; 2],
    slots: [[MatrixSlot; 2]; 2],
    /// Entries of the first equation at both nodes of `vbe` and `vbc`. The
    /// input is a quantity, not a current, so nothing flows back to ground.
    input: [[MatrixSlot; 2]; 2],
    output: Flow<1>,
}

impl ExcessPhase {
    fn new(
        layout: &mut dyn Layout,
        name: &str,
        ends: [Unknown; 2],
        controls: &[[Unknown; 2]; 2],
    ) -> Self {
        let unknowns =
            [layout.internal_node(name, "phase"), layout.internal_node(name, "phase_rate")];
        let slots = unknowns.map(|row| unknowns.map(|column| layout.entry(row, column)));
        Self {
            unknowns,
            slots,
            input: controls.map(|pair| pair.map(|column| layout.entry(unknowns[0], column))),
            output: Flow::new(layout, ends, &[[unknowns[0], Unknown::GROUND]]),
        }
    }

    /// Adds the filter and its output. `input` already has the sign of the device.
    fn stamp(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        polarity: f64,
        input: Dual<2>,
        delay: f64,
    ) {
        let [delayed, rate] = self.unknowns;
        let conductance = PHASE_SCALE;
        let third = conductance * delay / 3.0;
        let (y, z) = (cx.at(delayed), cx.at(rate));
        out.add_f(delayed, conductance * y - polarity * input.value);
        for ([plus, minus], slope) in self.input.iter().zip(input.slope) {
            out.add_g(*plus, -slope);
            out.add_g(*minus, slope);
        }
        out.add_f(rate, conductance * z);
        out.add_g(self.slots[0][0], conductance);
        out.add_g(self.slots[1][1], conductance);
        out.add_q(delayed, conductance * delay * y + third * z);
        out.add_q(rate, -conductance * delay * y);
        out.add_c(self.slots[0][0], conductance * delay);
        out.add_c(self.slots[0][1], third);
        out.add_c(self.slots[1][0], -conductance * delay);
        self.output.current(out, 1.0, Dual { value: conductance * y, slope: [conductance] });
    }
}

/// Positions of the nodes around the internal base, in the order of the
/// controls `vbe` and `vbc`.
const EMITTER: usize = 0;
const COLLECTOR: usize = 1;

/// Where the currents and charges of the transistor flow.
#[derive(Clone, Debug)]
struct Wiring {
    collector: Series,
    emitter: Series,
    /// External base to internal base, controlled by its own voltage, `vbe` and `vbc`.
    base: Option<Flow<3>>,
    /// The internal base in the centre, with the points at [`EMITTER`] and
    /// [`COLLECTOR`].
    inner: Star<2>,
    /// The charges at the emitter and at the collector junction.
    stored: [ChargeSlot; 2],
    external: Flow<1>,
    substrate: Flow<1>,
    phase: Option<ExcessPhase>,
}

/// The nodes of a transistor.
#[derive(Clone, Copy, Debug)]
struct Nodes {
    base: Unknown,
    inner_base: Unknown,
    inner_collector: Unknown,
    inner_emitter: Unknown,
    substrate: [Unknown; 2],
}

/// A bipolar transistor.
#[derive(Clone, Debug)]
pub(crate) struct Bjt {
    name: String,
    card: Written<BjtCard>,
    areas: [Option<f64>; 3],
    multiplier: f64,
    off: bool,
    initial: [Option<f64>; 2],
    temperature: InstanceTemperature,
    nodes: Nodes,
    wiring: Wiring,
    /// `vbe` and `vbc`.
    controls: Controls<2>,
    substrate: Controls<1>,
    law: BjtLaw,
}

impl Bjt {
    /// Builds a transistor. `terminals` are collector, base, emitter and substrate.
    pub(crate) fn new(
        spec: &ElementSpec,
        terminals: [Unknown; 4],
        card: Written<BjtCard>,
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let mut areas = [None; 3];
        for (area, name) in areas.iter_mut().zip(["area", "areab", "areac"]) {
            let value = reader.number(&[name])?;
            *area = value.map(|value| above_zero(&spec.name, name, value)).transpose()?;
        }
        let multiplier = reader.positive(&["m"], 1.0)?;
        let off = reader.flag("off")?;
        let ic = reader.list("ic", 2)?;
        let initial = [
            reader.number(&["icvbe"])?.or(ic.first().copied()),
            reader.number(&["icvce"])?.or(ic.get(1).copied()),
        ];
        let mut temperature = InstanceTemperature::read(&mut reader)?;
        reader.finish(&[])?;
        temperature.update(&spec.name, options)?;
        let law = card.at(&spec.name, &temperature, effective(areas))?;
        let (nodes, wiring) = wire(spec, terminals, &card, layout);
        let polarity = card.polarity;
        let controls = Controls::new(
            layout,
            [[nodes.inner_base, nodes.inner_emitter], [nodes.inner_base, nodes.inner_collector]],
            polarity,
        );
        let well = if card.vertical { polarity } else { -polarity };
        let substrate = Controls::new(layout, [nodes.substrate], well);
        Ok(Self {
            name: spec.name.clone(),
            card,
            areas,
            multiplier,
            off,
            initial,
            temperature,
            nodes,
            wiring,
            controls,
            substrate,
            law,
        })
    }

    fn refresh(&mut self) -> SimResult<()> {
        self.law = self.card.at(&self.name, &self.temperature, effective(self.areas))?;
        Ok(())
    }

    /// Starting guess for `vbe` and `vbc`.
    fn start(&self) -> [f64; 2] {
        let polarity = self.controls.polarity;
        match self.initial {
            [None, None] if self.off => [0.0, 0.0],
            [None, None] => [self.law.critical, 0.0],
            [vbe, vce] => {
                let vbe = vbe.map_or(self.law.critical, |vbe| polarity * vbe);
                [vbe, vce.map_or(0.0, |vce| vbe - polarity * vce)]
            }
        }
    }

    /// `vbe` and `vbc` from the `ic` parameters, or from the nodes without them.
    fn given(&self, [node_vbe, node_vbc]: [f64; 2]) -> [f64; 2] {
        let polarity = self.controls.polarity;
        let vbe = self.initial[0].map_or(node_vbe, |vbe| polarity * vbe);
        let vce = self.initial[1].map_or(node_vbe - node_vbc, |vce| polarity * vce);
        // The nodes are used unchanged, free of rounding, when nothing is given.
        if self.initial == [None, None] { [node_vbe, node_vbc] } else { [vbe, vbe - vce] }
    }

    /// Adds the current through the base resistance.
    fn stamp_base(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>, core: &Core) {
        let Some(base) = &self.wiring.base else { return };
        let volts = self.controls.polarity * cx.across(self.nodes.base, self.nodes.inner_base);
        let conductance = Dual::constant(self.multiplier) / core.base_resistance;
        let by = conductance.slope.map(|slope| slope * volts);
        let value =
            Dual { value: conductance.value * volts, slope: [conductance.value, by[0], by[1]] };
        base.current(out, self.controls.polarity, value);
    }

    /// Adds the capacitance outside the base resistance and the substrate junction.
    fn stamp_outside(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let polarity = self.controls.polarity;
        if !cx.at_rest {
            let vbx = polarity * cx.across(self.nodes.base, self.nodes.inner_collector);
            let charge = self.law.external_charge(vbx) * self.multiplier;
            self.wiring.external.charge(out, polarity, charge);
        }
        let limit = |[new]: [f64; 1], [old]: [f64; 1]| {
            [limit::junction(new, old, self.law.thermal, self.law.substrate_critical)]
        };
        let bias = self.substrate.bias(cx, out, [0.0], |nodes| nodes, limit);
        let (current, charge) = self.law.substrate(bias.at[0], cx.gmin);
        let (flow, sign) = (&self.wiring.substrate, self.substrate.polarity);
        flow.current(out, sign, (current * self.multiplier).linearised(&bias.offset));
        if !cx.at_rest {
            flow.charge(out, sign, (charge * self.multiplier).linearised(&bias.offset));
        }
    }

    /// The core equations at the voltages of the solver.
    fn operating_point(&self, cx: &EvalContext<'_>) -> Core {
        self.law.core(self.controls.voltages(cx), cx.gmin, true)
    }
}

/// Emitter, base and collector area; the last two default to the first.
fn effective([emitter, base, collector]: [Option<f64>; 3]) -> Areas {
    let emitter = emitter.unwrap_or(1.0);
    Areas { emitter, base: base.unwrap_or(emitter), collector: collector.unwrap_or(emitter) }
}

/// Creates the internal nodes and reserves every entry.
fn wire(
    spec: &ElementSpec,
    [collector, base, emitter, substrate]: [Unknown; 4],
    card: &BjtCard,
    layout: &mut dyn Layout,
) -> (Nodes, Wiring) {
    let name = &spec.name;
    let [has_collector, has_base, has_emitter, delayed] = card.nodes();
    let (collector_series, inner_collector) =
        Series::new(layout, name, "collector", collector, has_collector);
    let inner_base = if has_base { layout.node_behind(name, "base", base) } else { base };
    let (emitter_series, inner_emitter) =
        Series::new(layout, name, "emitter", emitter, has_emitter);
    let vbe = [inner_base, inner_emitter];
    let vbc = [inner_base, inner_collector];
    let collected = [inner_collector, inner_emitter];
    let external = [base, inner_collector];
    let well = [substrate, if card.vertical { inner_collector } else { inner_base }];
    let wiring = Wiring {
        collector: collector_series,
        emitter: emitter_series,
        base: has_base
            .then(|| Flow::new(layout, [base, inner_base], &[[base, inner_base], vbe, vbc])),
        inner: Star::reversed(layout, inner_base, [inner_emitter, inner_collector]),
        stored: std::array::from_fn(|_| layout.charge(&[vbe, vbc])),
        external: Flow::storing(layout, external, &[external]),
        substrate: Flow::storing(layout, well, &[well]),
        phase: delayed.then(|| ExcessPhase::new(layout, name, collected, &[vbe, vbc])),
    };
    let nodes = Nodes { base, inner_base, inner_collector, inner_emitter, substrate: well };
    (nodes, wiring)
}

impl DeviceModel for Bjt {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.temperature.update(&self.name, options)?;
        self.refresh()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let limit = |new: [f64; 2], old: [f64; 2]| {
            std::array::from_fn(|index| {
                limit::junction(new[index], old[index], self.law.thermal, self.law.critical)
            })
        };
        let bias = self.controls.bias(cx, out, self.start(), |new| self.given(new), limit);
        let core = self.law.core(bias.at, cx.gmin, !cx.at_rest);
        let polarity = self.controls.polarity;
        let (wiring, m) = (&self.wiring, self.multiplier);
        let mut currents = Totals::new(&bias.offset);
        match &wiring.phase {
            None => currents.add_between(COLLECTOR, EMITTER, (core.forward - core.reverse) * m),
            Some(phase) => {
                let forward = (core.forward * m).linearised(&bias.offset);
                phase.stamp(cx, out, polarity, forward, self.law.delay);
                currents.add_between(EMITTER, COLLECTOR, core.reverse * m);
            }
        }
        currents.add_from_centre(EMITTER, core.base_emitter * m);
        currents.add_from_centre(COLLECTOR, core.base_collector * m);
        wiring.inner.currents(out, polarity, &currents);
        if !cx.at_rest {
            let stored = [core.charge_be * m, core.charge_bc * m];
            let mut charges = Totals::new(&bias.offset);
            charges.add_from_centre(EMITTER, stored[0]);
            charges.add_from_centre(COLLECTOR, stored[1]);
            report(out, polarity, &wiring.stored, &stored);
            wiring.inner.charges(out, polarity, &charges);
        }
        self.stamp_base(cx, out, &core);
        self.stamp_outside(cx, out);
        wiring.collector.stamp(cx, out, self.multiplier * self.law.collector_conductance);
        wiring.emitter.stamp(cx, out, self.multiplier * self.law.emitter_conductance);
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        let core = self.operating_point(cx);
        let m = self.multiplier;
        let thermal = self.temperature.thermal_noise() * m;
        let mut list = NoiseList::new(&self.name, out);
        if let Some(ends) = self.wiring.collector.ends() {
            list.white("thermal_rc", ends, thermal * self.law.collector_conductance);
        }
        if let Some(ends) = self.wiring.emitter.ends() {
            list.white("thermal_re", ends, thermal * self.law.emitter_conductance);
        }
        let Nodes { base, inner_base, inner_collector, inner_emitter, .. } = self.nodes;
        if self.wiring.base.is_some() {
            list.white("thermal_rb", [base, inner_base], thermal / core.base_resistance.value);
        }
        let collected = core.forward.value - core.reverse.value - core.base_collector.value;
        let controlled = core.base_emitter.value + core.base_collector.value;
        list.shot("shot_collector", [inner_collector, inner_emitter], m * collected);
        list.shot("shot_base", [inner_base, inner_emitter], m * controlled);
        let density = m * self.card.flicker * controlled.abs().powf(self.card.flicker_exponent);
        list.flicker([inner_base, inner_emitter], controlled, density, 1.0);
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        let mut next = self.clone();
        match name {
            "area" => next.areas[0] = Some(above_zero(&self.name, name, value)?),
            "areab" => next.areas[1] = Some(above_zero(&self.name, name, value)?),
            "areac" => next.areas[2] = Some(above_zero(&self.name, name, value)?),
            "m" => next.multiplier = above_zero(&self.name, name, value)?,
            _ if next.temperature.set(name, value) => {}
            _ if next.card.change(name, value, |card| BjtCard::read(&self.name, card))? => {
                same_nodes(&self.name, name, self.card.nodes() == next.card.nodes())?;
            }
            _ => return Ok(false),
        }
        next.refresh()?;
        *self = next;
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        let mut list = vec![Tunable::new("area", effective(self.areas).emitter)];
        list.extend(multiplier(self.multiplier));
        let own = ["areab", "areac"].iter().zip(&self.areas[1..]);
        list.extend(own.filter_map(|(&name, &area)| Some(Tunable::new(name, area?))));
        list.push(Tunable::new("temp", self.temperature.kelvin() - CELSIUS));
        list.extend(self.card.tunables());
        list
    }

    /// Voltages have the sign of an npn transistor; currents flow into the
    /// terminals of the real one. This is the convention of ngspice.
    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let core = self.operating_point(cx);
        let m = self.multiplier;
        let polarity = self.controls.polarity;
        let [vbe, vbc] = self.controls.voltages(cx);
        let into_collector = core.forward.value - core.reverse.value - core.base_collector.value;
        let into_base = core.base_emitter.value + core.base_collector.value;
        let vsub = self.substrate.voltages(cx)[0];
        let (well_current, well_charge) = self.law.substrate(vsub, cx.gmin);
        let substrate = m * self.substrate.polarity * well_current.value;
        // What enters at the substrate leaves at the collector or at the base.
        let (at_collector, at_base) =
            if self.card.vertical { (substrate, 0.0) } else { (0.0, substrate) };
        let collector = m * polarity * into_collector - at_collector;
        let base = m * polarity * into_base - at_base;
        let vbx = polarity * cx.across(self.nodes.base, self.nodes.inner_collector);
        let transport = core.forward - core.reverse;
        let go = -transport.slope[1];
        let small_signal = |slope: f64| Some(m * slope);
        match name {
            "ic" => Some(collector),
            "ib" => Some(base),
            "ie" => Some(-collector - base - substrate),
            "isub" => Some(substrate),
            "vbe" => Some(vbe),
            "vbc" => Some(vbc),
            "vce" => Some(vbe - vbc),
            "gm" => small_signal(transport.slope[0] - go),
            "go" => small_signal(go),
            "gpi" => small_signal(core.base_emitter.slope[0]),
            "gmu" => small_signal(core.base_collector.slope[1]),
            "gx" if self.wiring.base.is_some() => small_signal(1.0 / core.base_resistance.value),
            "cpi" => small_signal(core.charge_be.slope[0]),
            "cmu" => small_signal(core.charge_bc.slope[1]),
            "cbx" => small_signal(self.law.external_charge(vbx).slope[0]),
            "csub" => small_signal(well_charge.slope[0]),
            "p" => Some(polarity * (collector * (vbe - vbc) + base * vbe)),
            "area" => Some(effective(self.areas).emitter),
            "m" => Some(m),
            "icvbe" => self.initial[0],
            "icvce" => self.initial[1],
            "temp" => Some(self.temperature.kelvin() - CELSIUS),
            _ => None,
        }
    }
}
