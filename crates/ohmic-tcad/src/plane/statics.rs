//! Static solutions of a device in two dimensions alone, at given voltages of its contacts.

use ohmic_linalg::{Lu, Pattern, SparseLu};

use crate::local::{ELECTRONS, HOLES, POTENTIAL, Point};
use crate::plane::cuts::{self, Cut};
use crate::plane::network::{Contacts, MOST_CONTACTS, Network};
use crate::plane::system::System;
use crate::solve::{SETTLED, largest, longest_step, take_step};

/// Iterations for the potential at equilibrium.
const EQUILIBRIUM_ITERATIONS: u32 = 500;
/// Steps of the voltage on the way to a bias, in volts.
const FIRST_BIAS: f64 = 0.2;
const SMALLEST_BIAS: f64 = 1e-3;
/// How close to a state with too much current the steps end, in volts.
const CLOSE_BIAS: f64 = 5e-3;

/// An iteration whose steps are so many times longer than those it may take leads nowhere.
const RUNAWAY: f64 = 10.0;

/// A static state.
#[derive(Clone, Debug)]
pub(crate) struct Bias {
    pub(crate) points: Vec<Point>,
    pub(crate) volts: Contacts,
}

/// A device at one temperature, ready to be solved.
#[derive(Clone, Debug)]
pub(crate) struct Statics {
    pub(crate) network: Network,
    /// The state without any voltage.
    pub(crate) equilibrium: Bias,
    /// Where the current into each contact is found.
    pub(crate) cuts: Vec<Cut>,
    /// The matrix with its factors at equilibrium. Every search starts with a copy of it, so that no
    /// result depends on what was solved before.
    system: System,
}

/// Where the search for a static state ends.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// Newton iterations of one step.
    pub(crate) iterations: u32,
    /// The largest currents into the contacts in A/cm.
    pub(crate) currents: Contacts,
}

/// How a static state answers to its voltages.
#[derive(Clone, Debug, Default)]
pub(crate) struct Answer {
    /// For each contact the steps of all nodes for one volt there.
    pub(crate) steps: Vec<Vec<Point>>,
    /// The currents into the contacts, the rows, by the voltages, the columns.
    pub(crate) conductances: [Contacts; MOST_CONTACTS],
}

/// `from + factor * step`.
fn along(from: Contacts, factor: f64, step: Contacts) -> Contacts {
    std::array::from_fn(|contact| from[contact] + factor * step[contact])
}

/// One volt at a contact.
fn one_at(contact: usize) -> Contacts {
    std::array::from_fn(|at| if at == contact { 1.0 } else { 0.0 })
}

/// The state without any voltage, by Newton iteration for the potentials alone.
fn find_equilibrium(network: &Network) -> Option<Bias> {
    let volts = network.thermal_voltage;
    let mut points: Vec<Point> = (0..network.len()).map(|node| network.neutral(node)).collect();
    let inner: Vec<usize> =
        (0..network.len()).filter(|node| network.contact_of[*node].is_none()).collect();
    let mut numbers = vec![usize::MAX; network.len()];
    inner.iter().enumerate().for_each(|(number, node)| numbers[*node] = number);
    let is_inner = |node: usize| numbers[node] != usize::MAX;
    let mut pairs: Vec<(usize, usize)> = (0..inner.len()).map(|at| (at, at)).collect();
    let mut slopes: Vec<f64> = vec![1.0; inner.len()];
    for edge in &network.edges {
        let [a, b] = edge.ends;
        if is_inner(a) && is_inner(b) {
            pairs.extend([(numbers[a], numbers[b]), (numbers[b], numbers[a])]);
            slopes.extend(network.couplings(edge));
        }
    }
    let (pattern, slots) = Pattern::from_pairs(inner.len(), &pairs).ok()?;
    let mut lu = Lu::new(&pattern).ok()?;
    for _ in 0..EQUILIBRIUM_ITERATIONS {
        let (values, by_charge) = network.poisson(&points);
        let mut matrix = vec![0.0; pattern.entry_count()];
        slots.iter().zip(&slopes).for_each(|(slot, slope)| matrix[*slot] += slope);
        for (at, node) in inner.iter().enumerate() {
            let [_, electrons, holes] = points[*node];
            matrix[slots[at]] -= by_charge[*node] * (electrons + holes) / volts;
        }
        let mut steps: Vec<f64> = inner.iter().map(|node| -values[*node]).collect();
        if !inner.is_empty() {
            lu.factor(&matrix).ok()?;
            lu.solve(&mut steps);
        }
        let most = largest(&steps);
        if !most.is_finite() {
            return None;
        }
        for (node, step) in inner.iter().zip(&steps) {
            // The carriers grow with the exponential, so far steps count logarithmically.
            let step = step.signum() * volts * (step.abs() / volts).ln_1p();
            points[*node] = network.at_equilibrium(*node, points[*node][POTENTIAL] + step);
        }
        if most < SETTLED {
            return Some(Bias { points, volts: [0.0; MOST_CONTACTS] });
        }
    }
    None
}

/// How a search for the state at some voltages ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// There.
    Wanted,
    /// Where more current than allowed would flow.
    Limited,
    /// Where no step leads on, however short it is.
    Nowhere,
}

impl Statics {
    /// Nothing if there is no equilibrium.
    pub(crate) fn new(network: Network) -> Option<Self> {
        let equilibrium = find_equilibrium(&network)?;
        let cut = |contact| cuts::around(&network, &equilibrium.points, contact);
        let cuts = (0..network.contacts).map(cut).collect();
        let mut system = System::new(&network, Vec::new())?;
        // A search is faster if it knows good pivots. It finds others where these are not.
        system.factor(&network, &equilibrium.points);
        Some(Self { network, equilibrium, cuts, system })
    }

    /// The state without any voltage.
    pub(crate) fn unbiased(&self) -> Bias {
        self.equilibrium.clone()
    }

    /// Moves the contacts of a state to other voltages, and nothing else.
    pub(crate) fn apply(&self, state: &mut Bias, volts: Contacts) {
        for (at, point) in state.points.iter_mut().enumerate() {
            if let Some(contact) = self.network.contact_of[at] {
                point[POTENTIAL] += volts[contact] - state.volts[contact];
            }
        }
        state.volts = volts;
    }

    /// Whether some node has none of its carriers, so that this is no state.
    pub(crate) fn lacks_carriers(&self, state: &Bias) -> bool {
        self.network.nodes.iter().zip(&state.points).any(|(node, point)| node.lacks_carriers(point))
    }

    /// The matrix for a search.
    pub(crate) fn system(&self) -> System {
        self.system.clone()
    }

    /// Newton iteration from a guess, whose contacts have the right values. Returns whether
    /// a solution was found, which then replaces the guess.
    pub(crate) fn settle(&self, system: &mut System, state: &mut Bias, limit: u32) -> bool {
        let longest = longest_step(&state.volts);
        if !system.prepare(&self.network, &state.points) {
            return false;
        }
        for _ in 0..limit {
            let Some(mut steps) = system.factor(&self.network, &state.points) else {
                return false;
            };
            if !system.solve_missing(&mut steps) {
                return false;
            }
            let steps = system.by_node(&self.network, &steps, [0.0; MOST_CONTACTS]);
            let most = steps.iter().map(|step| step[POTENTIAL].abs()).fold(0.0, f64::max);
            if most > RUNAWAY * longest {
                return false;
            }
            let mut has_arrived = true;
            for (at, (point, step)) in state.points.iter_mut().zip(&steps).enumerate() {
                if self.network.contact_of[at].is_none() {
                    has_arrived &= take_step(point, step, longest);
                }
            }
            if has_arrived {
                system.is_settled = true;
                return true;
            }
        }
        false
    }

    /// The static state at some voltages, by steps from another one, or the last one before too
    /// much current flows or no step is short enough. Says whether it is the wanted one.
    pub(crate) fn approach(
        &self,
        system: &mut System,
        start: Bias,
        volts: Contacts,
        limits: Limits,
    ) -> (Bias, End) {
        let begin = start.volts;
        let mut reached = start;
        let length = largest(&along(volts, -1.0, begin));
        if length == 0.0 {
            return (reached, End::Wanted);
        }
        let direction = along(volts, -1.0, begin).map(|part| part / length);
        // Where there is too much current, and how long the next step may be.
        let (mut way, mut ceiling, mut step) = (0.0, f64::INFINITY, FIRST_BIAS);
        while way < length {
            let next = (way + step).min(f64::midpoint(way, ceiling)).min(length);
            let wanted = if next == length { volts } else { along(begin, next, direction) };
            match self.at_voltages(system, &reached, wanted, limits.iterations) {
                Some(state) if self.is_within(&state, limits) => {
                    reached = state;
                    way = next;
                    step *= 2.0;
                }
                Some(_) => ceiling = next,
                None if next - way < SMALLEST_BIAS => {
                    system.is_settled = false;
                    return (reached, End::Nowhere);
                }
                None => step = (next - way) / 4.0,
            }
            if ceiling - way < CLOSE_BIAS {
                system.is_settled = false;
                return (reached, End::Limited);
            }
        }
        (reached, End::Wanted)
    }

    /// The static state at some voltages from that at others close to them.
    fn at_voltages(
        &self,
        system: &mut System,
        from: &Bias,
        volts: Contacts,
        iterations: u32,
    ) -> Option<Bias> {
        let step = along(volts, -1.0, from.volts);
        if !system.prepare(&self.network, &from.points) {
            return None;
        }
        system.factor(&self.network, &from.points)?;
        let steps = system.follow(step)?;
        let steps = system.by_node(&self.network, &steps, step);
        let mut state = Bias { points: from.points.clone(), volts };
        let longest = longest_step(&volts);
        for (at, (point, step)) in state.points.iter_mut().zip(&steps).enumerate() {
            // The contacts take their steps as a whole.
            match self.network.contact_of[at] {
                Some(_) => point[POTENTIAL] += step[POTENTIAL],
                None => {
                    take_step(point, step, longest);
                }
            }
        }
        self.settle(system, &mut state, iterations).then_some(state)
    }

    /// The currents into the contacts in A/cm.
    pub(crate) fn currents(&self, points: &[Point]) -> Contacts {
        self.at_contacts(|edge| self.network.total(edge, points).current)
    }

    /// What enters the contacts if so much goes through each edge. The largest part follows from
    /// the others: their sum is zero to rounding, and the rounding of a large current would hide
    /// a small one, such as that of the bulk of a transistor.
    fn at_contacts(&self, through: impl Fn(usize) -> f64) -> Contacts {
        let mut found = [0.0; MOST_CONTACTS];
        for (contact, cut) in self.cuts.iter().enumerate() {
            found[contact] = cut.iter().map(|(edge, sign)| sign * through(*edge)).sum();
        }
        let largest = (1..found.len())
            .fold(0, |most, at| if found[at].abs() > found[most].abs() { at } else { most });
        found[largest] = 0.0;
        found[largest] = -found.iter().sum::<f64>();
        found
    }

    /// Whether no contact has more current at a state than `limits` allow.
    pub(crate) fn is_within(&self, state: &Bias, limits: Limits) -> bool {
        let currents = self.currents(&state.points);
        currents.iter().zip(limits.currents).all(|(current, most)| current.abs() <= most)
    }

    /// How the currents change if the nodes move by `steps`, and how the displacement charges.
    fn changes(&self, points: &[Point], steps: &[Point]) -> [Contacts; 2] {
        let network = &self.network;
        let current = |edge: usize| {
            let total = network.total(edge, points);
            let ends = network.edges[edge].ends.into_iter().zip(total.current_by);
            let along: f64 = ends.map(|(end, by)| crate::solve::dot(&by, &steps[end])).sum();
            let across = total.by_fields.iter().map(|(field, slope)| slope * field.of(steps));
            along + across.sum::<f64>()
        };
        let charge = |edge: usize| {
            let [a, b] = network.edges[edge].ends;
            network.total(edge, points).charge_slope * (steps[a][POTENTIAL] - steps[b][POTENTIAL])
        };
        [self.at_contacts(current), self.at_contacts(charge)]
    }

    /// The answer of a static state to its voltages, or nothing if the matrix is singular there.
    ///
    /// `system` comes from the search for this state, or from [`system`](Self::system).
    pub(crate) fn answer(&self, system: &mut System, state: &Bias) -> Option<Answer> {
        let count = self.network.contacts;
        // The last step of the search was too small to change the matrix.
        if !system.is_settled {
            if !system.prepare(&self.network, &state.points) {
                return None;
            }
            system.factor(&self.network, &state.points)?;
        }
        let mut answer =
            Answer { steps: Vec::with_capacity(count), conductances: Default::default() };
        for contact in 0..count {
            let step = one_at(contact);
            let steps = system.follow(step)?;
            let steps = system.by_node(&self.network, &steps, step);
            let [currents, _] = self.changes(&state.points, &steps);
            for (row, current) in answer.conductances.iter_mut().zip(currents) {
                row[contact] = current;
            }
            answer.steps.push(steps);
        }
        Some(answer)
    }

    /// The capacitances between the contacts in F/cm at low frequencies: what grows with the
    /// angular frequency and leads by a quarter of a period.
    pub(crate) fn capacitances(
        &self,
        system: &mut System,
        state: &Bias,
        answer: &Answer,
    ) -> Option<[Contacts; MOST_CONTACTS]> {
        let mut found = [[0.0; MOST_CONTACTS]; MOST_CONTACTS];
        for (contact, steps) in answer.steps.iter().enumerate() {
            let mut right = vec![0.0; system.numbers.count];
            for (node, step) in steps.iter().enumerate() {
                if self.network.unknowns(node) == 3 {
                    let unit = self.network.nodes[node].unit_charge();
                    for carrier in [ELECTRONS, HOLES] {
                        right[system.numbers.of((node, carrier))] = -unit * step[carrier];
                    }
                }
            }
            if !system.solve(&mut right) {
                return None;
            }
            let moving = system.by_node(&self.network, &right, [0.0; MOST_CONTACTS]);
            let [currents, _] = self.changes(&state.points, &moving);
            let [_, charges] = self.changes(&state.points, steps);
            for (row, (current, charge)) in found.iter_mut().zip(currents.iter().zip(charges)) {
                row[contact] = current + charge;
            }
        }
        Some(found)
    }
}

#[cfg(test)]
#[path = "statics_tests.rs"]
mod tests;
