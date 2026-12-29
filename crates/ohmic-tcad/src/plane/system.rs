//! The linear equations for one step of the static search.

use std::sync::Arc;

use ohmic_linalg::{Lu, Pattern, SparseLu};

use crate::local::{ELECTRONS, HOLES, POTENTIAL, Point};
use crate::plane::network::{Contacts, Entry, Network, WellEdges};
use crate::plane::wells::{self, Well};

/// Says that a derivative has no place in the matrix.
const NOWHERE: usize = usize::MAX;

/// Which number each unknown of the inner nodes has.
#[derive(Clone, Debug)]
pub(crate) struct Numbers {
    first: Vec<usize>,
    pub(crate) count: usize,
}

impl Numbers {
    pub(crate) fn new(network: &Network) -> Self {
        let mut count = 0;
        let first = (0..network.len())
            .map(|node| {
                let first = count;
                count += network.unknowns(node);
                first
            })
            .collect();
        Self { first, count }
    }

    pub(crate) fn of(&self, (node, unknown): (usize, usize)) -> usize {
        self.first[node] + unknown
    }
}

/// The equation that the sum over a well replaces.
#[derive(Clone, Debug)]
struct Sum {
    row: usize,
    /// The equations in the sum.
    rows: Vec<usize>,
    edges: WellEdges,
    /// For each derivative of the sum its place in the matrix.
    slots: Vec<usize>,
}

/// The matrix with its factors.
#[derive(Clone, Debug)]
pub(crate) struct System {
    pub(crate) numbers: Arc<Numbers>,
    pub(crate) entries: Arc<Vec<Entry>>,
    wells: Vec<Well>,
    sums: Vec<Sum>,
    slots: Arc<Vec<usize>>,
    values: Vec<f64>,
    /// The derivatives by the voltages of the contacts: row, contact and value.
    by_contact: Vec<(usize, usize, f64)>,
    lu: Lu<f64>,
    /// Whether the factors are those of the state that the last search returned.
    pub(crate) is_settled: bool,
}

impl System {
    pub(crate) fn new(network: &Network, wells: Vec<Well>) -> Option<Self> {
        let numbers = Arc::new(Numbers::new(network));
        Self::with(network, wells, numbers, Arc::new(network.entries()))
    }

    fn with(
        network: &Network,
        wells: Vec<Well>,
        numbers: Arc<Numbers>,
        entries: Arc<Vec<Entry>>,
    ) -> Option<Self> {
        let row_of = |well: &Well| numbers.of((well.peak, well.carrier));
        let is_replaced = |row: usize| wells.iter().any(|well| row_of(well) == row);
        let mut pairs = Vec::with_capacity(entries.len());
        let mut slots = vec![NOWHERE; entries.len()];
        for (slot, entry) in slots.iter_mut().zip(&*entries) {
            let row = numbers.of(entry.equation);
            if network.contact_of[entry.unknown.0].is_none() && !is_replaced(row) {
                *slot = pairs.len();
                pairs.push((row, numbers.of(entry.unknown)));
            }
        }
        let flat = vec![[0.0; 3]; network.len()];
        let mut sums = Vec::with_capacity(wells.len());
        for well in &wells {
            let (row, edges) = (row_of(well), WellEdges::new(network, well));
            let mut slots = Vec::new();
            network.sum_of_well(&edges, &flat, |(node, unknown), _| {
                let is_unknown = unknown < network.unknowns(node);
                slots.push(if is_unknown { pairs.len() } else { NOWHERE });
                if is_unknown {
                    pairs.push((row, numbers.of((node, unknown))));
                }
            });
            let rows = well.nodes.iter().map(|node| numbers.of((*node, well.carrier))).collect();
            sums.push(Sum { row, rows, edges, slots });
        }
        let (pattern, places) = Pattern::from_pairs(numbers.count, &pairs).ok()?;
        let place = |slot: &mut usize| {
            if *slot != NOWHERE {
                *slot = places[*slot];
            }
        };
        slots.iter_mut().for_each(place);
        sums.iter_mut().flat_map(|sum| &mut sum.slots).for_each(place);
        Some(Self {
            values: vec![0.0; pattern.entry_count()],
            lu: Lu::new(&pattern).ok()?,
            slots: Arc::new(slots),
            by_contact: Vec::new(),
            numbers,
            entries,
            wells,
            sums,
            is_settled: false,
        })
    }

    /// Finds the wells of a state, which the equations of others close to it use, too. Returns
    /// whether there is a matrix for them.
    pub(crate) fn prepare(&mut self, network: &Network, points: &[Point]) -> bool {
        let mut wells = wells::find(network, points, ELECTRONS);
        wells.extend(wells::find(network, points, HOLES));
        if wells == self.wells {
            return true;
        }
        let next = Self::with(network, wells, self.numbers.clone(), self.entries.clone());
        next.map(|next| *self = next).is_some()
    }

    /// Takes the derivatives at some points, and returns what is missing in the equations
    /// there, or nothing if the matrix is singular.
    pub(crate) fn factor(&mut self, network: &Network, points: &[Point]) -> Option<Vec<f64>> {
        self.is_settled = false;
        let equations = network.equations(points);
        self.values.fill(0.0);
        self.by_contact.clear();
        for (slot, entry) in self.slots.iter().zip(&*self.entries) {
            let slope = equations.slope(network, entry);
            if let Some(value) = self.values.get_mut(*slot) {
                *value += slope;
            } else if let Some(contact) = network.contact_of[entry.unknown.0] {
                self.by_contact.push((self.numbers.of(entry.equation), contact, slope));
            }
        }
        let mut missing = vec![0.0; self.numbers.count];
        for (node, value) in equations.values.iter().enumerate() {
            for unknown in 0..network.unknowns(node) {
                missing[self.numbers.of((node, unknown))] = -value[unknown];
            }
        }
        for sum in &self.sums {
            let mut slots = sum.slots.iter();
            let value = network.sum_of_well(&sum.edges, points, |_, slope| {
                if let Some(value) = slots.next().and_then(|slot| self.values.get_mut(*slot)) {
                    *value += slope;
                }
            });
            missing[sum.row] = -value;
        }
        self.lu.factor(&self.values).ok()?;
        Some(missing)
    }

    /// How many numbers the factors have.
    #[cfg(test)]
    pub(crate) fn factor_entries(&self) -> usize {
        self.lu.stats().factor_entries
    }

    /// Solves for what [`factor`](Self::factor) returned, in place.
    pub(crate) fn solve_missing(&mut self, right: &mut [f64]) -> bool {
        self.lu.solve(right);
        right.iter().all(|value| value.is_finite())
    }

    /// Solves for a right side that has one number for each equation of a node, in place.
    pub(crate) fn solve(&mut self, right: &mut [f64]) -> bool {
        let sums: Vec<f64> =
            self.sums.iter().map(|sum| sum.rows.iter().map(|row| right[*row]).sum()).collect();
        for (sum, value) in self.sums.iter().zip(sums) {
            right[sum.row] = value;
        }
        self.solve_missing(right)
    }

    /// The steps of all inner unknowns for a step of the voltages.
    pub(crate) fn follow(&mut self, step: Contacts) -> Option<Vec<f64>> {
        let mut right = vec![0.0; self.numbers.count];
        for (row, contact, slope) in &self.by_contact {
            right[*row] -= slope * step[*contact];
        }
        self.solve(&mut right).then_some(right)
    }

    /// The steps by node of the inner unknowns, where the contacts have a step, too.
    pub(crate) fn by_node(&self, network: &Network, steps: &[f64], volts: Contacts) -> Vec<Point> {
        let of_node = |node: usize| {
            let mut step = Point::default();
            match network.contact_of[node] {
                Some(contact) => step[POTENTIAL] = volts[contact],
                None => {
                    for (unknown, step) in step.iter_mut().enumerate().take(network.unknowns(node))
                    {
                        *step = steps[self.numbers.of((node, unknown))];
                    }
                }
            }
            step
        };
        (0..network.len()).map(of_node).collect()
    }
}
