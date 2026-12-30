//! Stamping of a device whose nodes are all controlled by the voltages from one of them.
//!
//! A transistor has many currents and charges between the same few nodes. Added
//! one by one, each of them touches every matrix entry of both its nodes. Adding
//! them up by node first touches each entry once.

use ohmic_base::{MatrixSlot, Unknown};
use ohmic_device::{Detail, Layout, Sink};

/// A method of a [`Sink`] that adds a number at a place.
type Add<S, Place> = fn(&mut S, Place, f64);

use crate::dual::Dual;

/// The matrix entries of a centre node and the `N` nodes around it.
#[derive(Clone, Debug)]
pub struct Star<const N: usize> {
    centre: Unknown,
    points: [Unknown; N],
    /// Entries of each point by every point.
    slots: [[MatrixSlot; N]; N],
    /// Entry of each point by the centre.
    by_centre: [MatrixSlot; N],
    /// Entries of the centre by every point.
    of_centre: [MatrixSlot; N],
    corner: MatrixSlot,
    /// 1 when the controls are the voltages of the points above the centre,
    /// -1 when they are those of the centre above the points.
    sense: f64,
}

/// A flow, with its derivative by the voltage of the centre added.
#[derive(Clone, Copy, Debug)]
struct Row<const N: usize> {
    flow: Dual<N>,
    /// The sum of the slopes, which is minus the derivative by the centre in
    /// the sense of the controls.
    common: f64,
}

impl<const N: usize> Row<N> {
    const ZERO: Self = Self { flow: Dual::constant(0.0), common: 0.0 };

    fn add(&mut self, other: &Self) {
        self.flow = self.flow + other.flow;
        self.common += other.common;
    }

    fn subtract(&mut self, other: &Self) {
        self.flow = self.flow - other.flow;
        self.common -= other.common;
    }
}

/// What leaves each node, in total.
///
/// The total of the centre is the opposite of the others, and the derivatives
/// in a row add up to zero. Neither is used to save work: a large current
/// between two points, or large slopes that cancel in one flow, would leave
/// rounding errors where nothing flows.
#[derive(Clone, Copy, Debug)]
pub struct Totals<const N: usize> {
    points: [Row<N>; N],
    centre: Row<N>,
    /// The step along which every flow is continued, if there is one.
    offset: Option<[f64; N]>,
}

impl<const N: usize> Totals<N> {
    /// No flows yet. Those added are continued to first order from where the
    /// device was evaluated, `offset` away from the voltages of the solver.
    pub fn new(offset: &[f64; N]) -> Self {
        Self {
            points: [Row::ZERO; N],
            centre: Row::ZERO,
            // Limiting is rare, so the usual step is none at all.
            offset: (*offset != [0.0; N]).then_some(*offset),
        }
    }

    fn row(&self, flow: Dual<N>) -> Row<N> {
        let flow = match &self.offset {
            Some(offset) => flow.linearised(offset),
            None => flow,
        };
        Row { flow, common: flow.slope.iter().sum() }
    }

    /// Adds a flow from a point to the centre.
    pub fn add_to_centre(&mut self, from: usize, flow: Dual<N>) {
        let row = self.row(flow);
        self.points[from].add(&row);
        self.centre.subtract(&row);
    }

    /// Adds a flow from the centre to a point.
    pub fn add_from_centre(&mut self, to: usize, flow: Dual<N>) {
        let row = self.row(flow);
        self.points[to].subtract(&row);
        self.centre.add(&row);
    }

    /// Adds a flow from one point to another.
    pub fn add_between(&mut self, from: usize, to: usize, flow: Dual<N>) {
        let row = self.row(flow);
        self.points[from].add(&row);
        self.points[to].subtract(&row);
    }
}

impl<const N: usize> Star<N> {
    /// Reserves the entries of every pair of nodes. The controls of the device
    /// are the voltages of `points` above `centre`.
    pub fn new(layout: &mut dyn Layout, centre: Unknown, points: [Unknown; N]) -> Self {
        Self {
            centre,
            points,
            slots: points.map(|row| points.map(|column| layout.entry(row, column))),
            by_centre: points.map(|row| layout.entry(row, centre)),
            of_centre: points.map(|column| layout.entry(centre, column)),
            corner: layout.entry(centre, centre),
            sense: 1.0,
        }
    }

    /// Like [`Self::new`], but the controls are the voltages of `centre` above
    /// `points`.
    pub fn reversed(layout: &mut dyn Layout, centre: Unknown, points: [Unknown; N]) -> Self {
        Self { sense: -1.0, ..Self::new(layout, centre, points) }
    }

    /// Adds static currents. `polarity` is -1 for the p-type twin of a device.
    pub fn currents(&self, out: &mut impl Sink, polarity: f64, totals: &Totals<N>) {
        let is_done = out.with_stamps(|out| {
            self.add(out.f, out.g, polarity, totals);
            if let Some(details) = &mut out.details {
                self.describe(details.g, totals);
                for (node, row) in self.points.iter().zip(&totals.points) {
                    details.f[node.index()].add(polarity * row.flow.value);
                    details.f[self.centre.index()].add(-polarity * row.flow.value);
                }
            }
        });
        if !is_done {
            self.one_by_one(out, polarity, totals, (Sink::add_f, Sink::add_g));
        }
    }

    /// Adds charges in the same way.
    pub fn charges(&self, out: &mut impl Sink, polarity: f64, totals: &Totals<N>) {
        let is_done = out.with_stamps(|out| {
            self.add(out.q, out.c, polarity, totals);
            if let Some(details) = &mut out.details {
                self.describe(details.c, totals);
            }
        });
        if !is_done {
            self.one_by_one(out, polarity, totals, (Sink::add_q, Sink::add_c));
        }
    }

    /// The two signs of a p-type device cancel in every derivative.
    fn add(&self, values: &mut [f64], slopes: &mut [f64], polarity: f64, totals: &Totals<N>) {
        let mut stamp = |node: Unknown, row: &Row<N>, slots: &[MatrixSlot; N], by_centre: usize| {
            values[node.index()] += polarity * row.flow.value;
            for (slot, slope) in slots.iter().zip(row.flow.slope) {
                slopes[slot.index()] += self.sense * slope;
            }
            slopes[by_centre] -= self.sense * row.common;
        };
        for (at, row) in totals.points.iter().enumerate() {
            stamp(self.points[at], row, &self.slots[at], self.by_centre[at].index());
        }
        stamp(self.centre, &totals.centre, &self.of_centre, self.corner.index());
    }

    /// Hands the same numbers one by one to the methods for values and for slopes.
    fn one_by_one<S>(
        &self,
        out: &mut S,
        polarity: f64,
        totals: &Totals<N>,
        (add_value, add_slope): (Add<S, Unknown>, Add<S, MatrixSlot>),
    ) {
        let points =
            self.points.iter().zip(&totals.points).zip(self.slots.iter().zip(&self.by_centre));
        let points = points.map(|((node, row), (slots, by_centre))| (node, row, slots, by_centre));
        let centre = (&self.centre, &totals.centre, &self.of_centre, &self.corner);
        for (&node, row, slots, &by_centre) in points.chain([centre]) {
            add_value(out, node, polarity * row.flow.value);
            for (&slot, slope) in slots.iter().zip(row.flow.slope) {
                add_slope(out, slot, self.sense * slope);
            }
            add_slope(out, by_centre, -(self.sense * row.common));
        }
    }

    /// Notes every slope by itself, so that each row adds up to exactly zero.
    /// The flow at the centre is the opposite of those at the points, so that
    /// each column does as well.
    #[cold]
    fn describe(&self, details: &mut [Detail], totals: &Totals<N>) {
        for (at, row) in totals.points.iter().enumerate() {
            for (to, slope) in row.flow.slope.into_iter().enumerate() {
                let slope = self.sense * slope;
                details[self.slots[at][to].index()].add(slope);
                details[self.by_centre[at].index()].add(-slope);
                details[self.of_centre[to].index()].add(-slope);
                details[self.corner.index()].add(slope);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use ohmic_device::{CircuitLayout, Stamps};

    use super::*;
    use crate::stamp::Flow;

    /// Stamps the same two flows one by one and through a star.
    fn compare(sense: f64) {
        let mut layout = CircuitLayout::new();
        let [centre, a, b] = ["centre", "a", "b"].map(|name| layout.node(name));
        let star = if sense > 0.0 {
            Star::new(&mut layout, centre, [a, b])
        } else {
            Star::reversed(&mut layout, centre, [a, b])
        };
        let pairs = [a, b].map(|p| if sense > 0.0 { [p, centre] } else { [centre, p] });
        let single = Flow::new(&mut layout, [a, centre], &pairs);
        let across = Flow::new(&mut layout, [a, b], &pairs);
        let topology = layout.finish();
        let flows =
            [Dual { value: 2.0, slope: [3.0, 5.0] }, Dual { value: 7.0, slope: [11.0, 13.0] }];
        let stamp = |act: &dyn Fn(&mut Stamps<'_>)| {
            let (mut f, mut q) = (vec![0.0; 4], vec![0.0; 4]);
            let mut g = vec![0.0; topology.entries.len()];
            let mut c = g.clone();
            act(&mut Stamps {
                f: &mut f,
                q: &mut q,
                g: &mut g,
                c: &mut c,
                charges: &mut [],
                charge_slopes: &mut [],
                next_state: &mut [],
                limited: false,
                details: None,
            });
            (f, q, g, c)
        };
        let expected = stamp(&|out| {
            single.current(out, -1.0, flows[0]);
            across.current(out, -1.0, flows[1]);
            single.charge(out, -1.0, flows[1]);
        });
        let found = stamp(&|out| {
            let mut totals = Totals::new(&[0.0; 2]);
            totals.add_to_centre(0, flows[0]);
            totals.add_between(0, 1, flows[1]);
            star.currents(out, -1.0, &totals);
            let mut totals = Totals::new(&[0.0; 2]);
            totals.add_from_centre(0, flows[1] * -1.0);
            star.charges(out, -1.0, &totals);
        });
        assert_eq!(found, expected);
    }

    #[test]
    fn a_star_adds_up_to_its_flows() {
        compare(1.0);
        compare(-1.0);
    }
}
