//! Whether inductors that are coupled in pairs can exist together.

use std::collections::{BTreeMap, BTreeSet};

use ohmic_base::Span;

use crate::code;
use crate::elaborate::Elaborator;

/// Coefficients have about 16 digits. What is this close to the limit counts as on it.
const TOLERANCE: f64 = 1e-12;
/// The check takes time that grows with the cube of the number of inductors.
const MOST_CHECKED: usize = 1000;

/// Two inductors, by their full names, and their coefficient.
#[derive(Clone, Debug)]
pub(crate) struct Pair {
    pub(crate) names: [String; 2],
    pub(crate) coefficient: f64,
    pub(crate) span: Span,
}

impl Elaborator {
    /// Three inductors can give energy although no coefficient is beyond 1, for example when two of
    /// them are close to a third one and not coupled to each other.
    pub(crate) fn check_couplings(&mut self) {
        for system in systems_of(std::mem::take(&mut self.pairs)) {
            let numbers = numbered(&system);
            if system.len() < 2 || system.iter().any(|pair| pair.coefficient.abs() > 1.0) {
                // Each `K` alone was checked when it was read.
                continue;
            }
            let Some(span) = system.last().map(|pair| pair.span) else { continue };
            if numbers.len() > MOST_CHECKED {
                let message = format!(
                    "more than {MOST_CHECKED} inductors are coupled to each other: whether their \
                     coefficients are possible together was not checked"
                );
                self.scopes.warn(code::GIVES_ENERGY, message, span);
            } else if !stores_energy(coefficients(&system, &numbers)) {
                let names: Vec<_> =
                    numbers.keys().take(4).map(|name| format!("`{name}`")).collect();
                let others = if numbers.len() > names.len() { " and others" } else { "" };
                let message = format!(
                    "the coupling coefficients of {}{others} are not possible together: the \
                     inductors give energy, and the results of a transient analysis can grow \
                     without limit; {}",
                    names.join(", "),
                    advice(&system)
                );
                self.scopes.warn(code::GIVES_ENERGY, message, span);
            }
        }
    }
}

/// What to look for in a system that is not possible.
fn advice(system: &[Pair]) -> &'static str {
    let ordered = |pair: &Pair| {
        let [a, b] = pair.names.clone();
        if a < b { (a, b) } else { (b, a) }
    };
    if system.iter().map(ordered).collect::<BTreeSet<_>>().len() < system.len() {
        "a pair has more than one `K`, whose coefficients add"
    } else {
        "look for a pair without a `K`"
    }
}

/// The inductors of a system by name, each with its row in the matrix.
fn numbered(system: &[Pair]) -> BTreeMap<&str, usize> {
    let mut numbers: BTreeMap<&str, usize> =
        system.iter().flat_map(|pair| &pair.names).map(|name| (name.as_str(), 0)).collect();
    for (row, number) in numbers.values_mut().enumerate() {
        *number = row;
    }
    numbers
}

/// The matrix of all coefficients, with 1 on the diagonal.
fn coefficients(system: &[Pair], numbers: &BTreeMap<&str, usize>) -> Vec<Vec<f64>> {
    let size = numbers.len();
    let mut matrix = vec![vec![0.0; size]; size];
    for (row, values) in matrix.iter_mut().enumerate() {
        values[row] = 1.0;
    }
    for pair in system {
        let [a, b] = [0, 1].map(|end| numbers[pair.names[end].as_str()]);
        matrix[a][b] += pair.coefficient;
        matrix[b][a] += pair.coefficient;
    }
    matrix
}

/// The pairs, sorted into systems that have no inductor in common.
fn systems_of(pairs: Vec<Pair>) -> Vec<Vec<Pair>> {
    let mut systems: Vec<Vec<Pair>> = Vec::new();
    // The number of the system of each inductor. Joining two systems moves the smaller one.
    let mut places: BTreeMap<String, usize> = BTreeMap::new();
    for pair in pairs {
        let [a, b] = [0, 1].map(|end| places.get(&pair.names[end]).copied());
        let place = match (a, b) {
            (Some(a), Some(b)) if a != b => {
                let (from, to) = if systems[a].len() < systems[b].len() { (a, b) } else { (b, a) };
                let moved = std::mem::take(&mut systems[from]);
                for name in moved.iter().flat_map(|pair| &pair.names) {
                    places.insert(name.clone(), to);
                }
                systems[to].extend(moved);
                to
            }
            (Some(place), _) | (None, Some(place)) => place,
            (None, None) => {
                systems.push(Vec::new());
                systems.len() - 1
            }
        };
        for name in &pair.names {
            places.insert(name.clone(), place);
        }
        systems[place].push(pair);
    }
    systems.retain(|system| !system.is_empty());
    systems
}

/// Whether a symmetric matrix has no negative eigenvalue, by elimination with the largest diagonal
/// element first.
fn stores_energy(mut matrix: Vec<Vec<f64>>) -> bool {
    let size = matrix.len();
    let limit = TOLERANCE * size as f64;
    let mut rest: Vec<usize> = (0..size).collect();
    while let Some(place) = (0..rest.len())
        .max_by(|&a, &b| matrix[rest[a]][rest[a]].total_cmp(&matrix[rest[b]][rest[b]]))
    {
        let pivot = rest.swap_remove(place);
        let value = matrix[pivot][pivot];
        if value <= limit {
            // Nothing is left. A matrix without negative eigenvalues has only zeros in this place.
            rest.push(pivot);
            return rest
                .iter()
                .all(|&row| rest.iter().all(|&column| matrix[row][column].abs() <= limit));
        }
        let line = matrix[pivot].clone();
        for &row in &rest {
            let factor = line[row] / value;
            for &column in &rest {
                matrix[row][column] -= factor * line[column];
            }
        }
        if rest.iter().any(|&row| matrix[row][row] < -limit) {
            return false;
        }
    }
    true
}
