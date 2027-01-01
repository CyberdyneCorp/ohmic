//! The nodes of the power MOSFET and the currents and charges between them.

use ohmic_base::Unknown;
use ohmic_device::{EvalContext, Layout, Stamps};

use super::card::{HeatPath, Parts};
use crate::dual::Dual;
use crate::stamp::Flow;

/// Siemens between the amperes that feed the diffusion charge and the volts of
/// its unknown. It makes `vntol` on that unknown mean `abstol` amperes.
const RECOVERY_SCALE: f64 = 1e-6;

/// The terminals of an element.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Terminals {
    pub(crate) drain: Unknown,
    pub(crate) gate: Unknown,
    pub(crate) source: Unknown,
    /// Junction and case, whose voltages are temperatures in degrees Celsius.
    pub(crate) thermal: Option<[Unknown; 2]>,
}

/// A path on which power turns into heat. Its controls are voltages, the first
/// of which lies across it, and at the end the temperature.
#[derive(Clone, Debug)]
pub(super) struct Path<const N: usize> {
    pub(super) ends: [Unknown; 2],
    controls: [[Unknown; 2]; N],
    flow: Flow<N>,
    /// The power, as a current into the junction node.
    heat: Option<Flow<N>>,
}

impl<const N: usize> Path<N> {
    /// `ends` is where the current leaves and enters; the power is its product
    /// with the voltage of control number `across`.
    fn new(
        layout: &mut dyn Layout,
        ends: [Unknown; 2],
        controls: [[Unknown; 2]; N],
        thermal: Option<[Unknown; 2]>,
    ) -> Self {
        let heat =
            thermal.map(|[junction, _]| Flow::new(layout, [Unknown::GROUND, junction], &controls));
        Self { ends, controls, flow: Flow::new(layout, ends, &controls), heat }
    }

    /// The controlling voltages, with the sign of an n-type device.
    pub(super) fn voltages(&self, cx: &EvalContext<'_>, polarity: f64) -> [f64; N] {
        self.controls.map(|[plus, minus]| polarity * cx.across(plus, minus))
    }

    /// Adds `current`, which flows with the voltage `across`, and its power.
    /// Both are continued along `offset` to the voltages of the solver.
    pub(super) fn stamp(
        &self,
        out: &mut Stamps<'_>,
        polarity: f64,
        current: Dual<N>,
        across: Dual<N>,
        offset: &[f64; N],
    ) {
        self.conduct(out, polarity, current, offset);
        self.warm(out, polarity, current * across, offset);
    }

    /// Adds a current without its power.
    pub(super) fn conduct(
        &self,
        out: &mut Stamps<'_>,
        polarity: f64,
        current: Dual<N>,
        offset: &[f64; N],
    ) {
        self.flow.current(out, polarity, current.linearised(offset));
    }

    /// Adds the power that turns into heat, if that has somewhere to go.
    pub(super) fn warm(
        &self,
        out: &mut Stamps<'_>,
        polarity: f64,
        power: Dual<N>,
        offset: &[f64; N],
    ) {
        if let Some(heat) = &self.heat {
            // Power has no sign to change, but its controls have.
            heat.current(out, polarity, power.linearised(offset) * polarity);
        }
    }
}

/// The path of heat from the junction to the case and from there to the ambient.
#[derive(Clone, Debug)]
pub(super) struct HeatFlow {
    pub(super) junction: Unknown,
    case: Unknown,
    to_case: Flow<1>,
    to_ambient: Flow<1>,
    stored: Flow<1>,
}

impl HeatFlow {
    fn new(layout: &mut dyn Layout, [junction, case]: [Unknown; 2]) -> Self {
        [junction, case].into_iter().for_each(|node| layout.other_quantity(node));
        let [inner, outer] = [[junction, Unknown::GROUND], [case, Unknown::GROUND]];
        Self {
            junction,
            case,
            to_case: Flow::new(layout, [junction, case], &[[junction, case]]),
            to_ambient: Flow::new(layout, outer, &[outer]),
            stored: Flow::storing(layout, inner, &[inner]),
        }
    }

    /// Adds the heat that flows away from `multiplier` transistors into an
    /// ambient of `ambient` degrees Celsius, and the heat they store.
    pub(super) fn stamp(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        path: HeatPath,
        ambient: f64,
        multiplier: f64,
    ) {
        let (junction, case) = (cx.at(self.junction), cx.at(self.case));
        let through = |rise: f64, factor: f64| Dual { value: rise * factor, slope: [factor] };
        self.to_case.current(out, 1.0, through(junction - case, multiplier / path.to_case));
        self.to_ambient.current(out, 1.0, through(case - ambient, multiplier / path.to_ambient));
        self.stored.charge(out, 1.0, through(junction, multiplier * path.capacitance));
    }
}

/// The diffusion charge of a diode with soft recovery (`vp`).
///
/// Its unknown is the current `y` that would keep up the charge `tt y`, with
/// `y + vp tt dy/dt = i`, where `i` is the static current of the junction. The
/// junction then carries `y + tt dy/dt` in place of `i`: the model of Tseng and Pan.
#[derive(Clone, Debug)]
pub(super) struct Recovery {
    unknown: Unknown,
    own: Flow<1>,
    input: Flow<2>,
    output: Flow<1>,
}

impl Recovery {
    fn new(layout: &mut dyn Layout, name: &str, path: &Path<2>) -> Self {
        let unknown = layout.internal_node(name, "recovery");
        let grounded = [unknown, Unknown::GROUND];
        Self {
            unknown,
            own: Flow::new(layout, grounded, &[grounded]),
            input: Flow::new(layout, [Unknown::GROUND, unknown], &path.controls),
            output: Flow::storing(layout, path.ends, &[grounded]),
        }
    }

    /// Replaces the static current `ideal` of the junction. Returns what is
    /// left of the static current.
    pub(super) fn stamp(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        polarity: f64,
        ideal: Dual<2>,
        [transit, lag]: [f64; 2],
    ) {
        let own = Dual { value: RECOVERY_SCALE * cx.at(self.unknown), slope: [RECOVERY_SCALE] };
        self.own.current(out, 1.0, own);
        self.own.charge(out, 1.0, own * (transit * lag));
        self.input.current(out, polarity, ideal);
        self.output.current(out, 1.0, own);
        self.output.charge(out, 1.0, own * transit);
    }
}

/// Where the currents and charges of a transistor flow.
#[derive(Clone, Debug)]
pub(super) struct Wiring {
    /// Controlled by its own voltage and that between the outer drain and source.
    pub(super) drain: Option<Path<3>>,
    pub(super) source: Option<Path<2>>,
    pub(super) gate: Option<Path<2>>,
    pub(super) body: Option<Path<2>>,
    pub(super) shunt: Option<Path<2>>,
    /// From the inner drain to the inner source, by `vds`, `vgs` and temperature.
    pub(super) channel: Path<3>,
    /// From the outer source, behind the lead of the body, to the outer drain.
    pub(super) junction: Path<2>,
    pub(super) junction_charge: Flow<2>,
    pub(super) recovery: Option<Recovery>,
    pub(super) gate_source: Flow<1>,
    pub(super) gate_drain: Flow<1>,
    pub(super) heat: Option<HeatFlow>,
}

impl Wiring {
    pub(super) fn new(
        layout: &mut dyn Layout,
        name: &str,
        terminals: Terminals,
        parts: Parts,
    ) -> Self {
        let Terminals { drain, gate, source, thermal } = terminals;
        let heat = [thermal.map_or(Unknown::GROUND, |[junction, _]| junction), Unknown::GROUND];
        let mut inner = |outer: Unknown, exists: bool, suffix: &str| {
            if exists { layout.node_behind(name, suffix, outer) } else { outer }
        };
        let inner_drain = inner(drain, parts.drain, "drain");
        let inner_source = inner(source, parts.source, "source");
        let inner_gate = inner(gate, parts.gate, "gate");
        let anode = inner(source, parts.body, "body");
        let mut lead = |from: Unknown, to: Unknown| {
            (from != to).then(|| Path::new(layout, [from, to], [[from, to], heat], thermal))
        };
        let source_lead = lead(inner_source, source);
        let gate_lead = lead(gate, inner_gate);
        let body_lead = lead(source, anode);
        let shunt = if parts.shunt { lead(drain, source) } else { None };
        let drain_lead = parts.drain.then(|| {
            let controls = [[drain, inner_drain], [drain, source], heat];
            Path::new(layout, [drain, inner_drain], controls, thermal)
        });
        let ends = [inner_drain, inner_source];
        let junction = Path::new(layout, [anode, drain], [[anode, drain], heat], thermal);
        let stored = |layout: &mut dyn Layout, to: Unknown| {
            Flow::storing(layout, [inner_gate, to], &[[inner_gate, to]])
        };
        Self {
            drain: drain_lead,
            source: source_lead,
            gate: gate_lead,
            body: body_lead,
            shunt,
            channel: Path::new(layout, ends, [ends, [inner_gate, inner_source], heat], thermal),
            junction_charge: Flow::storing(layout, junction.ends, &junction.controls),
            recovery: parts.soft.then(|| Recovery::new(layout, name, &junction)),
            junction,
            gate_source: stored(layout, inner_source),
            gate_drain: stored(layout, inner_drain),
            heat: thermal.map(|nodes| HeatFlow::new(layout, nodes)),
        }
    }

    /// The pairs of nodes whose voltages Newton iteration must approach with
    /// care: `vgs`, `vds`, the junction and the temperature.
    pub(super) fn limited(&self) -> [[Unknown; 2]; 4] {
        let [vds, vgs, heat] = self.channel.controls;
        [vgs, vds, self.junction.controls[0], heat]
    }
}
