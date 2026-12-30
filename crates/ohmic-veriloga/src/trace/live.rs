//! What depends on the solution, on time or on noise.

use super::{Axis, Cell, Integral, NoiseUse, Number, Tracer, Unknown, drive};
use crate::form::{
    BranchId, ExprId, ExprKind, Laplace, NodeId, NoiseId, Polynomial, Quantity, Spectrum,
    TimeIntegral,
};
use crate::graph::{Id, Operation, Source};
use crate::problem::{Checked, Problem, code};
use crate::source::Place;
use crate::structure::Extra;

impl Tracer<'_> {
    pub(super) fn dynamic(&mut self, id: ExprId) -> Checked<Cell> {
        let module = self.module;
        let expr = module.expr(id);
        let place = expr.place;
        Ok(match &expr.kind {
            ExprKind::Potential(branch) => Cell::real(self.potential(*branch)),
            ExprKind::Flow(branch) => Cell::real(self.flow(*branch, place)?),
            ExprKind::TerminalFlow(node) => {
                let extra = self.extra(Extra::Terminal(*node), place)?;
                Cell::real(self.extra_axis(extra))
            }
            ExprKind::TimeDerivative { value, .. } => {
                let charge = self.real_number(*value)?;
                Cell::Real(Number { charge, ..Number::ZERO })
            }
            ExprKind::TimeIntegral(integral) => {
                self.outside_live_loops(place, "an integral")?;
                Cell::real(self.integral(id, integral)?)
            }
            ExprKind::Noise(source) => {
                self.outside_live_loops(place, "noise")?;
                Cell::Real(self.noise(*source)?)
            }
            ExprKind::PartialDerivative { value, by } => {
                self.outside_live_loops(place, "`ddx`")?;
                let value = self.real_number(*value)?;
                Cell::real(self.partial(value, *by))
            }
            ExprKind::Limit { value, method, arguments } => {
                self.outside_live_loops(place, "`$limit`")?;
                Cell::real(self.limit(*value, method, arguments)?)
            }
            ExprKind::Laplace(filter) => {
                self.outside_live_loops(place, "a filter")?;
                Cell::Real(self.filter(id, filter)?)
            }
            ExprKind::Transition(transition) => Cell::real(self.transition(transition, place)?),
            ExprKind::Slew { value, rise, fall } => {
                Cell::real(self.slew(*value, [*rise, *fall], place)?)
            }
            ExprKind::Delay { value, delay, longest } => {
                Cell::real(self.delay(id, *value, *delay, *longest)?)
            }
            ExprKind::LastCrossing { value, direction } => {
                Cell::real(self.last_crossing(*value, *direction, place)?)
            }
            _ => return Err(Box::new(Problem::unsupported(place, "this function"))),
        })
    }

    /// The node that stands for this one, or nothing for ground.
    fn root(&self, node: NodeId) -> Option<Unknown> {
        let root = self.structure.map_or(Some(node), |known| known.roots[node.index()]);
        root.map(Unknown::Node)
    }

    /// The same, but a node that `ddx` tells apart stands for itself.
    fn name(&self, node: NodeId) -> Option<Unknown> {
        let is_named = self.named.get(node.index()).copied().unwrap_or(true);
        if is_named { Some(Unknown::Node(node)) } else { self.root(node) }
    }

    /// The difference of two unknowns, one axis for both directions.
    pub(super) fn axis(&mut self, names: [Option<Unknown>; 2]) -> Id {
        let [high, low] = names;
        if high == low {
            return Id::ZERO;
        }
        if let Some(axis) = self.axes.get(&[low, high]).copied() {
            let turned = self.graph().live(Source::Axis(axis));
            return self.graph().negate(turned);
        }
        let axis = match self.axes.get(&names) {
            Some(axis) => *axis,
            None => {
                let ends = names.map(|name| match name? {
                    Unknown::Node(node) => self.root(node),
                    extra @ Unknown::Extra(_) => Some(extra),
                });
                let axis = self.new_axis(Axis { ends, names, limit: None });
                self.axes.insert(names, axis);
                axis
            }
        };
        self.graph().live(Source::Axis(axis))
    }

    pub(super) fn new_axis(&mut self, axis: Axis) -> u32 {
        self.out.axes.push(axis);
        self.out.axes.len() as u32 - 1
    }

    fn potential(&mut self, branch: BranchId) -> Id {
        let branch = &self.module.branches[branch.index()];
        self.axis([branch.high, branch.low].map(|node| self.name(node?)))
    }

    fn flow(&mut self, branch: BranchId, place: Place) -> Checked<Id> {
        if self.structure.is_some_and(|known| known.is_open[branch.index()]) {
            return Ok(Id::ZERO);
        }
        let extra = self.extra(Extra::Flow(branch), place)?;
        Ok(self.extra_axis(extra))
    }

    fn partial(&mut self, value: Id, by: Quantity) -> Id {
        let unknown = match by {
            Quantity::Potential(node) => self.name(node),
            Quantity::Flow(branch) => {
                self.extras.get(&Extra::Flow(branch)).map(|extra| Unknown::Extra(*extra))
            }
        };
        let mut sum = Id::ZERO;
        if unknown.is_none() {
            return sum;
        }
        for axis in 0..self.out.axes.len() as u32 {
            let [high, low] = self.out.axes[axis as usize].names;
            if high != unknown && low != unknown {
                continue;
            }
            let slope = self.graph().derive(value, axis);
            sum = if high == unknown {
                self.graph().add(sum, slope)
            } else {
                self.graph().subtract(sum, slope)
            };
        }
        sum
    }

    fn integral(&mut self, id: ExprId, integral: &TimeIntegral) -> Checked<Id> {
        let place = self.place(id);
        if integral.reset.is_some() {
            let what = "`idt` with a reset, whose third argument is not constant zero,";
            return Err(Box::new(Problem::unsupported(place, what)));
        }
        let slope = self.real_number(integral.value)?;
        let initial = integral.initial.map(|id| self.real_number(id)).transpose()?;
        let count = self.next_use(Extra::Integral(id, 0));
        let extra = self.extra(Extra::Integral(id, count), place)?;
        self.out.integrals.push(Integral { extra, slope, initial });
        let value = self.extra_axis(extra);
        let Some(modulus) = integral.modulus else { return Ok(value) };
        let modulus = self.real_number(modulus)?;
        let turns = self.graph().divide(slope, modulus);
        self.note_turning(turns);
        let offset = match integral.offset {
            Some(offset) => self.real_number(offset)?,
            None => Id::ZERO,
        };
        // The unknown goes on without a jump, and only the result wraps around.
        let above = self.graph().subtract(value, offset);
        let turns = self.graph().divide(above, modulus);
        let turns = self.graph().unary(Operation::Floor, turns);
        let whole = self.graph().multiply(turns, modulus);
        Ok(self.graph().subtract(value, whole))
    }

    fn noise(&mut self, source: NoiseId) -> Checked<Number> {
        let ids = match &self.module.noise[source.index()].spectrum {
            Spectrum::White { power } => vec![*power],
            Spectrum::Flicker { power, exponent } => vec![*power, *exponent],
            Spectrum::Table { points, .. } => points.iter().flat_map(|(a, b)| [*a, *b]).collect(),
        };
        let mut values = Vec::new();
        for id in ids {
            values.push(self.real_number(id)?);
        }
        let count = self.next_use(Extra::Noise(source, 0));
        self.out.noise.push(NoiseUse { key: (source, count), values });
        let index = self.out.noise.len() as u32 - 1;
        Ok(Number { noise: vec![(index, Id::ONE)], ..Number::ZERO })
    }

    /// `y = N(s)/D(s) u` with the unknowns `w, s w, s^2 w, ...` for which
    /// `D(s) w = u`. Then `y` is a sum of them.
    fn filter(&mut self, id: ExprId, filter: &Laplace) -> Checked<Number> {
        let place = self.place(id);
        let input = self.real_number(filter.value)?;
        let above = self.polynomial(&filter.numerator)?;
        let below = self.polynomial(&filter.denominator)?;
        let order = below.len().saturating_sub(1);
        if below.is_empty() || above.len() > below.len() {
            let message = "a filter needs a denominator, of at least the degree of the numerator";
            return Err(Box::new(Problem::error(code::BAD_VALUE, place, message)));
        }
        let count = self.next_use(Extra::State(id, 0, 0));
        let mut states = Vec::new();
        for index in 0..order {
            states.push(self.extra(Extra::State(id, count, index as u32), place)?);
        }
        let values: Vec<Id> = states.iter().map(|extra| self.extra_axis(*extra)).collect();
        // The highest derivative follows from the others and the input.
        let mut rest = input;
        for (value, factor) in values.iter().zip(&below) {
            let part = self.graph().multiply(*value, *factor);
            rest = self.graph().subtract(rest, part);
        }
        let highest = self.graph().divide(rest, below[order]);
        for (index, extra) in states.iter().enumerate() {
            let next = values.get(index + 1).copied().unwrap_or(highest);
            let still = self.graph().negate(next);
            self.out.equations.push((*extra, [still, values[index]]));
        }
        let mut sum = Id::ZERO;
        for (value, factor) in values.iter().chain([&highest]).zip(&above) {
            let part = self.graph().multiply(*value, *factor);
            sum = self.graph().add(sum, part);
        }
        Ok(Number::plain(sum))
    }

    /// The coefficients of a polynomial, from that of the power 0 on. The last one is
    /// not zero.
    fn polynomial(&mut self, polynomial: &Polynomial) -> Checked<Vec<Id>> {
        let (Polynomial::Coefficients(ids) | Polynomial::Roots(ids)) = polynomial;
        let mut numbers = Vec::new();
        for id in ids {
            let value = self.real_number(*id)?;
            if self.out.graph.is_live(value) {
                let what = "a filter whose coefficients depend on the solution";
                return Err(Box::new(Problem::unsupported(self.place(*id), what)));
            }
            numbers.push(value);
        }
        if matches!(polynomial, Polynomial::Roots(_)) {
            let place = ids.first().map_or(Place::START, |id| self.place(*id));
            numbers = self.expand(&numbers, place)?;
        }
        while let Some(last) = numbers.last().copied()
            && self.graph().decide(last) == Some(false)
        {
            numbers.pop();
        }
        Ok(numbers)
    }

    /// Multiplies the factors `1 - s/r`, or `s` for a root of zero.
    fn expand(&mut self, roots: &[Id], place: Place) -> Checked<Vec<Id>> {
        let mut product = vec![[Id::ONE, Id::ZERO]];
        for root in roots.chunks(2) {
            let (real, imaginary) = (root[0], root.get(1).copied().unwrap_or(Id::ZERO));
            let is_zero =
                [real, imaginary].iter().all(|id| self.graph().decide(*id) == Some(false));
            let graph = self.graph();
            // `-1/r` as a complex number.
            let factor = if is_zero {
                [[Id::ZERO, Id::ZERO], [Id::ONE, Id::ZERO]]
            } else {
                let (a, b) = (graph.multiply(real, real), graph.multiply(imaginary, imaginary));
                let square = graph.add(a, b);
                let (turned, up) = (graph.negate(real), graph.divide(imaginary, square));
                [[Id::ONE, Id::ZERO], [graph.divide(turned, square), up]]
            };
            let mut next = vec![[Id::ZERO; 2]; product.len() + 1];
            for (power, [a, b]) in product.iter().enumerate() {
                for (step, [c, d]) in factor.iter().enumerate() {
                    let [ac, bd] = [[a, c], [b, d]].map(|[x, y]| graph.multiply(*x, *y));
                    let [ad, bc] = [[a, d], [b, c]].map(|[x, y]| graph.multiply(*x, *y));
                    let (real, imaginary) = (graph.subtract(ac, bd), graph.add(ad, bc));
                    let sum = &mut next[power + step];
                    *sum = [graph.add(sum[0], real), graph.add(sum[1], imaginary)];
                }
            }
            product = next;
        }
        let is_real = |[real, imaginary]: &[Id; 2]| {
            let [real, imaginary] =
                [real, imaginary].map(|id| self.out.graph.number(*id).unwrap_or(0.0));
            imaginary.abs() <= 1e-9 * real.abs()
        };
        if !product.iter().all(is_real) {
            let message = "complex roots of a filter must come in conjugate pairs";
            return Err(Box::new(Problem::error(code::BAD_VALUE, place, message)));
        }
        Ok(product.into_iter().map(|[real, _]| real).collect())
    }

    /// Adds to the flow or potential of a branch.
    pub(super) fn contribute(
        &mut self,
        branch: BranchId,
        is_potential: bool,
        is_noise: bool,
        value: &Number,
    ) {
        let [kind_at, flow_at, potential_at] = self.branch_cells(branch);
        let kind = self.cells[kind_at].id().unwrap_or(Id::ZERO);
        let (own, at) =
            if is_potential { (drive::POTENTIAL, potential_at) } else { (drive::FLOW, flow_at) };
        let own = self.graph().literal(own);
        let is_own = self.graph().binary(Operation::Equal, kind, own);
        let old = match &self.cells[at] {
            Cell::Real(number) => number.clone(),
            _ => Number::ZERO,
        };
        // Contributions to the other quantity are gone.
        let kept = old.or(self.graph(), is_own, &Number::ZERO);
        let mut sum = kept.add(self.graph(), value);
        let mut next = own;
        if is_noise && !is_potential {
            // Noise alone does not open a branch whose potential is given.
            let driven = self.graph().literal(drive::POTENTIAL);
            let is_driven = self.graph().binary(Operation::Equal, kind, driven);
            sum = old.or(self.graph(), is_driven, &sum);
            next = self.graph().select(is_driven, driven, own);
        }
        self.set(at, Cell::Real(sum));
        self.set(kind_at, Cell::Whole(next));
    }

    /// Finds the flow of a branch for which something becomes zero.
    pub(super) fn constrain(&mut self, branch: BranchId, residual: Number) {
        let [kind, _, potential] = self.branch_cells(branch);
        let own = self.graph().literal(drive::CONSTRAINT);
        self.set(potential, Cell::Real(residual));
        self.set(kind, Cell::Whole(own));
    }
}
