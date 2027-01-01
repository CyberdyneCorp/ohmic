//! The nodes of a transistor and the currents and charges between them, after
//! figure 3 of "VBIC Description and Derivation Details".

use ohmic_base::Unknown;
use ohmic_device::{EvalContext, Layout, Stamps};

use super::card::Parts;
use super::law::{At, CONTROLS, WARMTH};
use crate::dual::Dual;
use crate::excess_phase::ExcessPhase;
use crate::stamp::{Controls, Flow};

/// The terminals of an element.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Terminals {
    pub(crate) collector: Unknown,
    pub(crate) base: Unknown,
    pub(crate) emitter: Unknown,
    pub(crate) substrate: Unknown,
    /// Its voltage is the temperature rise in kelvin.
    pub(crate) warmth: Option<Unknown>,
}

/// The nodes behind the resistances. Without its resistance a node is the one
/// outside of it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Inner {
    /// Behind the extrinsic and the epitaxial collector resistance.
    pub(super) buried: Unknown,
    pub(super) collector: Unknown,
    /// Behind the extrinsic and the intrinsic base resistance.
    pub(super) outer_base: Unknown,
    pub(super) base: Unknown,
    pub(super) emitter: Unknown,
    pub(super) substrate: Unknown,
    /// Base of the parasitic transistor.
    pub(super) parasitic: Unknown,
}

impl Inner {
    fn new(layout: &mut dyn Layout, name: &str, outer: Terminals, parts: Parts) -> Self {
        let mut behind = |outer: Unknown, exists: bool, suffix: &str| {
            if exists { layout.node_behind(name, suffix, outer) } else { outer }
        };
        let buried = behind(outer.collector, parts.collector, "collector");
        let outer_base = behind(outer.base, parts.base, "base");
        Self {
            buried,
            collector: behind(buried, parts.epitaxial, "inner_collector"),
            outer_base,
            base: behind(outer_base, parts.inner_base, "inner_base"),
            emitter: behind(outer.emitter, parts.emitter, "emitter"),
            substrate: behind(outer.substrate, parts.substrate, "substrate"),
            parasitic: behind(buried, parts.parasitic_base, "parasitic_base"),
        }
    }

    /// The pairs of nodes whose voltages control the device, in the order of
    /// the slopes of [`At`]: first the voltages of [`Voltages`](super::law::Voltages).
    fn controls(self, warmth: Unknown) -> [[Unknown; 2]; CONTROLS] {
        [
            [self.base, self.emitter],
            [self.outer_base, self.emitter],
            [self.base, self.collector],
            [self.base, self.buried],
            [self.outer_base, self.parasitic],
            [self.substrate, self.parasitic],
            [warmth, Unknown::GROUND],
        ]
    }
}

/// A current or charge that depends on `N` of the controls.
#[derive(Clone, Debug)]
pub(super) struct Branch<const N: usize> {
    pub(super) ends: [Unknown; 2],
    by: [usize; N],
    flow: Flow<N>,
    /// Its power, as a current into the node of the temperature.
    heat: Option<Flow<N>>,
}

impl<const N: usize> Branch<N> {
    fn pick(&self, value: At, offset: &[f64; CONTROLS]) -> Dual<N> {
        let value = value.linearised(offset);
        Dual { value: value.value, slope: self.by.map(|control| value.slope[control]) }
    }

    /// Adds `current`, which flows with the voltage `across`, and its power.
    pub(super) fn conduct(&self, out: &mut Stamps<'_>, at: &Place, current: At, across: At) {
        self.flow.current(out, at.polarity, self.pick(current, &at.offset));
        self.warm(out, at, current * across);
    }

    /// Adds power that turns into heat, if that has somewhere to go.
    pub(super) fn warm(&self, out: &mut Stamps<'_>, at: &Place, power: At) {
        if let Some(heat) = &self.heat {
            // Power has no sign to change, but its controls have.
            heat.current(out, at.polarity, self.pick(power, &at.offset) * at.polarity);
        }
    }

    pub(super) fn charge(&self, out: &mut Stamps<'_>, at: &Place, charge: At) {
        self.flow.charge(out, at.polarity, self.pick(charge, &at.offset));
    }

    /// The controls it depends on.
    pub(super) fn select(&self, value: At, offset: &[f64; CONTROLS]) -> Dual<N> {
        self.pick(value, offset)
    }
}

/// What every branch needs to add itself: the sign of the device, its
/// multiplier, and how far the solver is from where it was evaluated.
#[derive(Clone, Copy, Debug)]
pub(super) struct Place {
    pub(super) polarity: f64,
    pub(super) multiplier: f64,
    pub(super) offset: [f64; CONTROLS],
}

/// A resistance between a terminal and the node behind it.
#[derive(Clone, Debug)]
pub(super) struct Lead {
    pub(super) ends: [Unknown; 2],
    /// Controlled by its own voltage and the temperature.
    flow: Flow<2>,
    heat: Option<Flow<2>>,
}

impl Lead {
    /// Adds the current through `siemens`, whose slope is by the temperature.
    /// The voltage of a lead is not limited.
    pub(super) fn stamp(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        at: &Place,
        siemens: Dual<1>,
    ) {
        let [across, _] =
            Dual::variables([at.polarity * cx.across(self.ends[0], self.ends[1]), 0.0]);
        let current = across * siemens.lift([1]) * at.multiplier;
        let offset = [0.0, at.offset[WARMTH]];
        self.flow.current(out, at.polarity, current.linearised(&offset));
        if let Some(heat) = &self.heat {
            let power = (current * across).linearised(&offset);
            heat.current(out, at.polarity, power * at.polarity);
        }
    }
}

/// A capacitance that does not depend on anything.
#[derive(Clone, Debug)]
pub(super) struct Overlap {
    ends: [Unknown; 2],
    flow: Flow<1>,
}

impl Overlap {
    fn new(layout: &mut dyn Layout, ends: [Unknown; 2]) -> Self {
        Self { ends, flow: Flow::storing(layout, ends, &[ends]) }
    }

    pub(super) fn stamp(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>, farads: f64) {
        let volts = cx.across(self.ends[0], self.ends[1]);
        self.flow.charge(out, 1.0, Dual { value: farads * volts, slope: [farads] });
    }
}

/// The way of the heat from the transistor to its surroundings.
#[derive(Clone, Debug)]
pub(super) struct HeatFlow {
    pub(super) node: Unknown,
    flow: Flow<1>,
}

impl HeatFlow {
    fn new(layout: &mut dyn Layout, node: Unknown) -> Self {
        layout.other_quantity(node);
        let ends = [node, Unknown::GROUND];
        Self { node, flow: Flow::storing(layout, ends, &[ends]) }
    }

    pub(super) fn stamp(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        [conductance, capacitance]: [f64; 2],
    ) {
        let rise = cx.at(self.node);
        let through = |factor: f64| Dual { value: rise * factor, slope: [factor] };
        self.flow.current(out, 1.0, through(conductance));
        self.flow.charge(out, 1.0, through(capacitance));
    }
}

/// The branches of figure 3 that carry a static current.
#[derive(Clone, Debug)]
pub(super) struct Currents {
    pub(super) transport: Branch<3>,
    pub(super) emitter: Branch<2>,
    pub(super) outer_emitter: Branch<2>,
    pub(super) collector: Branch<3>,
    pub(super) parasitic_emitter: Branch<2>,
    pub(super) parasitic_collector: Branch<2>,
    pub(super) parasitic: Branch<4>,
    pub(super) epitaxial: Option<Branch<3>>,
    pub(super) inner_base: Option<Branch<4>>,
    pub(super) parasitic_base: Option<Branch<6>>,
}

/// The branches that store a charge.
#[derive(Clone, Debug)]
pub(super) struct Stores {
    pub(super) emitter: Branch<3>,
    pub(super) outer_emitter: Branch<2>,
    pub(super) collector: Branch<2>,
    pub(super) outer_collector: Branch<2>,
    pub(super) parasitic_emitter: Branch<3>,
    pub(super) parasitic_collector: Branch<2>,
}

/// Where the currents and charges of a transistor flow.
#[derive(Clone, Debug)]
pub(super) struct Wiring {
    pub(super) terminals: Terminals,
    pub(super) inner: Inner,
    pub(super) currents: Currents,
    pub(super) stores: Stores,
    /// Collector, base, emitter and substrate.
    pub(super) leads: [Option<Lead>; 4],
    /// From the base to the emitter and to the collector.
    pub(super) overlaps: [Overlap; 2],
    pub(super) phase: Option<ExcessPhase<3>>,
    pub(super) heat: Option<HeatFlow>,
}

/// Positions among the controls, in the order of [`Inner::controls`].
const EMITTER: usize = 0;
const OUTER_EMITTER: usize = 1;
const COLLECTOR: usize = 2;
const OUTER_COLLECTOR: usize = 3;
const PARASITIC_EMITTER: usize = 4;
const PARASITIC_COLLECTOR: usize = 5;

/// Reserves the entries of branches.
struct Wirer<'a> {
    layout: &'a mut dyn Layout,
    controls: [[Unknown; 2]; CONTROLS],
    /// Where power goes, if the transistor heats itself.
    heated: Option<Unknown>,
}

impl Wirer<'_> {
    fn current<const N: usize>(&mut self, ends: [Unknown; 2], by: [usize; N]) -> Branch<N> {
        let controls = by.map(|control| self.controls[control]);
        let heat =
            self.heated.map(|node| Flow::new(self.layout, [Unknown::GROUND, node], &controls));
        Branch { ends, by, flow: Flow::new(self.layout, ends, &controls), heat }
    }

    fn store<const N: usize>(&mut self, ends: [Unknown; 2], by: [usize; N]) -> Branch<N> {
        let controls = by.map(|control| self.controls[control]);
        Branch { ends, by, flow: Flow::storing(self.layout, ends, &controls), heat: None }
    }

    /// A resistance between two nodes, unless they are the same.
    fn lead(&mut self, ends: [Unknown; 2], exists: bool) -> Option<Lead> {
        exists.then(|| {
            let controls = [ends, self.controls[WARMTH]];
            let heat =
                self.heated.map(|node| Flow::new(self.layout, [Unknown::GROUND, node], &controls));
            Lead { ends, flow: Flow::new(self.layout, ends, &controls), heat }
        })
    }

    fn currents(&mut self, inner: Inner, parts: Parts) -> Currents {
        let Inner { buried, collector, outer_base, base, emitter, substrate, parasitic } = inner;
        Currents {
            transport: self.current([collector, emitter], [EMITTER, COLLECTOR, WARMTH]),
            emitter: self.current([base, emitter], [EMITTER, WARMTH]),
            outer_emitter: self.current([outer_base, emitter], [OUTER_EMITTER, WARMTH]),
            collector: self.current([base, collector], [EMITTER, COLLECTOR, WARMTH]),
            parasitic_emitter: self.current([outer_base, parasitic], [PARASITIC_EMITTER, WARMTH]),
            parasitic_collector: self
                .current([substrate, parasitic], [PARASITIC_COLLECTOR, WARMTH]),
            parasitic: self.current(
                [outer_base, substrate],
                [COLLECTOR, PARASITIC_EMITTER, PARASITIC_COLLECTOR, WARMTH],
            ),
            epitaxial: parts
                .epitaxial
                .then(|| self.current([buried, collector], [COLLECTOR, OUTER_COLLECTOR, WARMTH])),
            inner_base: parts.inner_base.then(|| {
                self.current([outer_base, base], [EMITTER, OUTER_EMITTER, COLLECTOR, WARMTH])
            }),
            parasitic_base: parts.parasitic_base.then(|| {
                let by =
                    [EMITTER, OUTER_EMITTER, COLLECTOR, OUTER_COLLECTOR, PARASITIC_EMITTER, WARMTH];
                self.current([parasitic, buried], by)
            }),
        }
    }

    fn stores(&mut self, inner: Inner) -> Stores {
        let Inner { buried, collector, outer_base, base, emitter, substrate, parasitic } = inner;
        Stores {
            emitter: self.store([base, emitter], [EMITTER, COLLECTOR, WARMTH]),
            outer_emitter: self.store([outer_base, emitter], [OUTER_EMITTER, WARMTH]),
            collector: self.store([base, collector], [COLLECTOR, WARMTH]),
            outer_collector: self.store([base, buried], [OUTER_COLLECTOR, WARMTH]),
            parasitic_emitter: self
                .store([outer_base, parasitic], [COLLECTOR, PARASITIC_EMITTER, WARMTH]),
            parasitic_collector: self.store([substrate, parasitic], [PARASITIC_COLLECTOR, WARMTH]),
        }
    }
}

impl Wiring {
    /// `is_heated` tells whether the power of the transistor warms it.
    pub(super) fn new(
        layout: &mut dyn Layout,
        name: &str,
        terminals: Terminals,
        parts: Parts,
        is_heated: bool,
    ) -> Self {
        let inner = Inner::new(layout, name, terminals, parts);
        let heated = terminals.warmth.filter(|_| is_heated);
        let controls = inner.controls(heated.unwrap_or(Unknown::GROUND));
        let Terminals { collector, base, emitter, substrate, warmth } = terminals;
        let mut wirer = Wirer { layout, controls, heated };
        let currents = wirer.currents(inner, parts);
        let stores = wirer.stores(inner);
        let leads = [
            wirer.lead([collector, inner.buried], parts.collector),
            wirer.lead([base, inner.outer_base], parts.base),
            wirer.lead([inner.emitter, emitter], parts.emitter),
            wirer.lead([substrate, inner.substrate], parts.substrate),
        ];
        let phase = parts.delayed.then(|| {
            let by = [EMITTER, COLLECTOR, WARMTH].map(|control| controls[control]);
            ExcessPhase::new(layout, name, currents.transport.ends, &by)
        });
        Self {
            terminals,
            inner,
            currents,
            stores,
            leads,
            overlaps: [[base, emitter], [base, collector]].map(|ends| Overlap::new(layout, ends)),
            phase,
            heat: warmth.map(|node| HeatFlow::new(layout, node)),
        }
    }

    /// The controls of the device with room for their last values.
    pub(super) fn controls(&self, layout: &mut dyn Layout, polarity: f64) -> Controls<CONTROLS> {
        let warmth = self.currents.transport.heat.as_ref().and(self.terminals.warmth);
        Controls::new(layout, self.inner.controls(warmth.unwrap_or(Unknown::GROUND)), polarity)
    }

    pub(super) fn is_heated(&self) -> bool {
        self.currents.transport.heat.is_some()
    }
}
