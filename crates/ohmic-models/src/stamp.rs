//! Reserved equations and matrix entries, and how currents are added to them.

use ohmic_base::{MatrixSlot, StateSlot, Unknown};
use ohmic_device::{ChargeSlot, EvalContext, InducedNoise, Layout, NoiseSource, Sink, Stamps};

use crate::dual::Dual;
use crate::physics::CHARGE;

/// A current (or charge) that leaves one node and enters another, controlled by `N` voltages.
#[derive(Clone, Debug)]
pub struct Flow<const N: usize> {
    from: Unknown,
    to: Unknown,
    /// For each control: the entries of both nodes by the plus and minus side.
    slots: [[MatrixSlot; 4]; N],
    /// Where the charge is reported, if this is one.
    stored: Option<ChargeSlot>,
}

impl<const N: usize> Flow<N> {
    /// Reserves entries. Each control is the voltage from its first to its second unknown.
    pub fn new(
        layout: &mut dyn Layout,
        [from, to]: [Unknown; 2],
        controls: &[[Unknown; 2]; N],
    ) -> Self {
        let slots = controls.map(|[plus, minus]| {
            [(from, plus), (from, minus), (to, plus), (to, minus)]
                .map(|(row, column)| layout.entry(row, column))
        });
        Self { from, to, slots, stored: None }
    }

    /// Like [`Self::new`], for a charge that is stored between the nodes.
    pub fn storing(
        layout: &mut dyn Layout,
        ends: [Unknown; 2],
        controls: &[[Unknown; 2]; N],
    ) -> Self {
        Self { stored: Some(layout.charge(controls)), ..Self::new(layout, ends, controls) }
    }

    /// The nodes that it leaves and enters.
    pub(crate) fn ends(&self) -> [Unknown; 2] {
        [self.from, self.to]
    }

    /// Adds a static current. `polarity` is -1 for the p-type twin of a device, whose
    /// currents and controlling voltages both change sign.
    pub fn current(&self, out: &mut impl Sink, polarity: f64, value: Dual<N>) {
        out.add_f(self.from, polarity * value.value);
        out.add_f(self.to, -polarity * value.value);
        self.slopes(&value.slope, |slot, slope| out.add_g(slot, slope));
    }

    /// Adds a charge that sits on `from`, with its opposite on `to`.
    pub fn charge(&self, out: &mut impl Sink, polarity: f64, value: Dual<N>) {
        out.add_q(self.from, polarity * value.value);
        out.add_q(self.to, -polarity * value.value);
        self.slopes(&value.slope, |slot, slope| out.add_c(slot, slope));
        if let Some(slot) = self.stored {
            out.store(slot, polarity * value.value, &value.slope);
        }
    }

    /// The two signs of a p-type device cancel in every derivative.
    pub(crate) fn slopes(&self, slope: &[f64; N], mut add: impl FnMut(MatrixSlot, f64)) {
        for (slots, slope) in self.slots.iter().zip(slope) {
            for (slot, sign) in slots.iter().zip([1.0, -1.0, -1.0, 1.0]) {
                add(*slot, sign * slope);
            }
        }
    }
}

/// Reports charges one by one, each in the slot at the same position.
pub fn report<const N: usize, const K: usize>(
    out: &mut impl Sink,
    polarity: f64,
    slots: &[ChargeSlot; K],
    charges: &[Dual<N>; K],
) {
    for (slot, charge) in slots.iter().zip(charges) {
        out.store(*slot, polarity * charge.value, &charge.slope);
    }
}

/// A constant conductance between two nodes.
#[derive(Clone, Debug)]
pub struct Conductance(Flow<1>);

impl Conductance {
    /// Reserves the entries of a conductance.
    pub fn new(layout: &mut dyn Layout, ends: [Unknown; 2]) -> Self {
        Self(Flow::new(layout, ends, &[ends]))
    }

    /// Adds the current through `siemens`.
    pub fn stamp(&self, cx: &EvalContext<'_>, out: &mut impl Sink, siemens: f64) {
        self.0.current(out, 1.0, Dual { value: siemens * self.voltage(cx), slope: [siemens] });
    }

    /// Voltage from the first to the second end.
    pub fn voltage(&self, cx: &EvalContext<'_>) -> f64 {
        cx.across(self.0.from, self.0.to)
    }

    /// The two ends.
    pub fn ends(&self) -> [Unknown; 2] {
        self.0.ends()
    }
}

/// A series resistance: an internal node and its conductance, or a plain wire.
#[derive(Clone, Debug)]
pub struct Series(Option<Conductance>);

impl Series {
    /// Splits off an internal node named `suffix` when there is a resistance.
    /// Returns the node on the inner side, which starts at the voltage of `outer`
    /// under `uic`.
    pub fn new(
        layout: &mut dyn Layout,
        instance: &str,
        suffix: &str,
        outer: Unknown,
        resistive: bool,
    ) -> (Self, Unknown) {
        if !resistive {
            return (Self(None), outer);
        }
        let inner = layout.node_behind(instance, suffix, outer);
        (Self(Some(Conductance::new(layout, [outer, inner]))), inner)
    }

    /// Adds the current through the resistance, if there is one.
    pub fn stamp(&self, cx: &EvalContext<'_>, out: &mut impl Sink, siemens: f64) {
        if let Some(conductance) = &self.0 {
            conductance.stamp(cx, out, siemens);
        }
    }

    /// The nodes of the resistance, if there is one.
    pub fn ends(&self) -> Option<[Unknown; 2]> {
        self.0.as_ref().map(Conductance::ends)
    }
}

/// The current unknown of an element whose voltage is prescribed.
#[derive(Clone, Debug)]
pub(crate) struct VoltageBranch {
    ends: [Unknown; 2],
    /// The branch current.
    pub(crate) current: Unknown,
    slots: [(MatrixSlot, f64); 4],
}

impl VoltageBranch {
    /// Reserves the branch named after the element.
    pub(crate) fn new(layout: &mut dyn Layout, name: &str, ends: [Unknown; 2]) -> Self {
        let current = layout.branch(name);
        let slots = [
            (layout.entry(ends[0], current), 1.0),
            (layout.entry(ends[1], current), -1.0),
            (layout.entry(current, ends[0]), 1.0),
            (layout.entry(current, ends[1]), -1.0),
        ];
        Self { ends, current, slots }
    }

    /// Adds the branch current to both nodes and `v(first) - v(second)` to the
    /// branch equation. The caller subtracts the prescribed voltage.
    pub(crate) fn stamp(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        self.stamp_current(cx, out);
        out.add_f(self.current, self.voltage(cx));
        for (slot, value) in &self.slots[2..] {
            out.add_g(*slot, *value);
        }
    }

    /// Adds the branch current to both nodes, and nothing to the branch equation.
    pub(crate) fn stamp_current(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let current = cx.at(self.current);
        out.add_f(self.ends[0], current);
        out.add_f(self.ends[1], -current);
        for (slot, value) in &self.slots[..2] {
            out.add_g(*slot, *value);
        }
    }

    /// Voltage from the first to the second end.
    pub(crate) fn voltage(&self, cx: &EvalContext<'_>) -> f64 {
        cx.across(self.ends[0], self.ends[1])
    }

    /// The matrix slots it adds to.
    pub(crate) fn slots(&self) -> [MatrixSlot; 4] {
        self.slots.map(|(slot, _)| slot)
    }
}

/// The controlling voltages of a nonlinear device and their values in the last iteration.
#[derive(Clone, Debug)]
pub struct Controls<const N: usize> {
    pairs: [[Unknown; 2]; N],
    state: [StateSlot; N],
    /// 1, or -1 for a p-type device.
    pub polarity: f64,
}

/// Where a device evaluates its equations.
#[derive(Clone, Copy, Debug)]
pub struct Bias<const N: usize> {
    /// Controlling voltages, limited.
    pub at: [f64; N],
    /// Distance from there to the voltages of the solver.
    pub offset: [f64; N],
}

impl<const N: usize> Controls<N> {
    /// Reserves state for the voltage across each pair.
    pub fn new(layout: &mut dyn Layout, pairs: [[Unknown; 2]; N], polarity: f64) -> Self {
        Self { pairs, state: std::array::from_fn(|_| layout.state()), polarity }
    }

    /// Voltages of the solver, with the sign of an n-type device.
    pub fn voltages(&self, cx: &EvalContext<'_>) -> [f64; N] {
        self.pairs.map(|[plus, minus]| self.polarity * cx.across(plus, minus))
    }

    /// Voltages at the last accepted time point, if there is one.
    pub fn accepted(&self, cx: &EvalContext<'_>) -> Option<[f64; N]> {
        cx.accepted.map(|state| self.state.map(|slot| state[slot.index()]))
    }

    /// Chooses where to evaluate: `start` when there is no earlier iteration,
    /// otherwise what `limit(new, old)` allows. When a transient starts from
    /// initial conditions it is `given(new)`, without a correction. Saves the choice for the next
    /// iteration and reports whether it differs from the solver's voltages.
    pub fn bias(
        &self,
        cx: &EvalContext<'_>,
        out: &mut impl Sink,
        start: [f64; N],
        given: impl FnOnce([f64; N]) -> [f64; N],
        limit: impl FnOnce([f64; N], [f64; N]) -> [f64; N],
    ) -> Bias<N> {
        let new = self.voltages(cx);
        let at = if cx.from_initial_conditions {
            given(new)
        } else if cx.first_iteration {
            start
        } else {
            limit(new, self.state.map(|slot| cx.state[slot.index()]))
        };
        let exact = cx.from_initial_conditions;
        out.limit(!exact && at != new);
        for (slot, value) in self.state.iter().zip(at) {
            out.save(*slot, value);
        }
        Bias {
            at,
            offset: std::array::from_fn(|index| if exact { 0.0 } else { new[index] - at[index] }),
        }
    }
}

/// Collects the noise generators of one element.
pub struct NoiseList<'a> {
    element: &'a str,
    out: &'a mut Vec<NoiseSource>,
}

impl<'a> NoiseList<'a> {
    /// Starts a list for `element`.
    pub fn new(element: &'a str, out: &'a mut Vec<NoiseSource>) -> Self {
        Self { element, out }
    }

    /// Adds noise that does not depend on frequency, in A²/Hz.
    pub fn white(&mut self, mechanism: &str, ends: [Unknown; 2], density: f64) {
        if density > 0.0 {
            self.push(mechanism, ends, density, 0.0, 1.0);
        }
    }

    /// Adds the shot noise of a current.
    pub fn shot(&mut self, mechanism: &str, ends: [Unknown; 2], current: f64) {
        self.white(mechanism, ends, 2.0 * CHARGE * current.abs());
    }

    /// Adds noise with density `at_one_hertz / f^exponent`, that of a slow change
    /// of `current`, which flows from the first of `ends` to the second. If it is
    /// negative the ends change places, so that the noise turns with it.
    pub fn flicker(
        &mut self,
        [from, to]: [Unknown; 2],
        current: f64,
        at_one_hertz: f64,
        exponent: f64,
    ) {
        if at_one_hertz > 0.0 {
            let ends = if current < 0.0 { [to, from] } else { [from, to] };
            self.push("flicker", ends, 0.0, at_one_hertz, exponent);
        }
    }

    /// Adds white noise that also induces a current elsewhere.
    pub fn inducing(
        &mut self,
        mechanism: &str,
        ends: [Unknown; 2],
        density: f64,
        induced: InducedNoise,
    ) {
        if density > 0.0 || induced.white > 0.0 {
            self.push(mechanism, ends, density, 0.0, 1.0);
            if let Some(source) = self.out.last_mut() {
                source.induced = Some(induced);
            }
        }
    }

    fn push(
        &mut self,
        mechanism: &str,
        [from, to]: [Unknown; 2],
        white: f64,
        flicker: f64,
        exponent: f64,
    ) {
        let name = format!("{}.{mechanism}", self.element);
        self.out.push(NoiseSource { name, from, to, white, flicker, exponent, induced: None });
    }
}
