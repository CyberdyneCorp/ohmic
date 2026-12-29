//! What a device remembers of its last static solution, to hold back an iteration that runs away.

use crate::plane::network::{Contacts, MOST_CONTACTS};
use crate::solve::largest;

/// A current that is never too much for one iteration, in A per cm of width.
const FREE_CURRENT: f64 = 1e-4;
/// How many times the expected current one iteration may have, and how that grows as long as
/// the circuit insists on the same voltages.
pub(crate) const CAUTION: f64 = 2.0;
const PATIENCE: f64 = 10.0;
/// How far a voltage may be from another that counts as the same, in volts.
const CLOSE_VOLTAGE: f64 = 1e-7;

/// The last static solution, per cm of width and with voltages from the origin.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Memory {
    pub(crate) volts: Contacts,
    pub(crate) currents: Contacts,
    pub(crate) conductances: [Contacts; MOST_CONTACTS],
    /// The voltages that the circuit had, and how much current it was allowed.
    pub(crate) wanted: Contacts,
    pub(crate) patience: f64,
}

/// How many numbers these are.
pub(crate) const MEMORY: usize = MOST_CONTACTS * (MOST_CONTACTS + 3) + 1;

impl Memory {
    pub(crate) fn to_array(self) -> [f64; MEMORY] {
        let mut numbers = [self.patience; MEMORY];
        let groups = [self.volts, self.currents, self.wanted].into_iter().chain(self.conductances);
        for (number, value) in numbers.iter_mut().zip(groups.flatten()) {
            *number = value;
        }
        numbers
    }

    pub(crate) fn from_array(numbers: [f64; MEMORY]) -> Self {
        let group =
            |at: usize| std::array::from_fn(|contact| numbers[MOST_CONTACTS * at + contact]);
        Self {
            volts: group(0),
            currents: group(1),
            wanted: group(2),
            conductances: std::array::from_fn(|row| group(3 + row)),
            patience: numbers[MEMORY - 1],
        }
    }

    /// How many times the expected current is allowed at the voltages `wanted`.
    pub(crate) fn patience(&self, wanted: Contacts) -> f64 {
        let moved: Contacts = std::array::from_fn(|at| wanted[at] - self.wanted[at]);
        let is_moved = largest(&moved) > CLOSE_VOLTAGE;
        if is_moved { CAUTION } else { (PATIENCE * self.patience).min(f64::MAX) }
    }

    /// The currents that are not too much at the voltages `wanted`.
    pub(crate) fn allowed(&self, wanted: Contacts) -> Contacts {
        std::array::from_fn(|row| {
            let by_voltage = self.conductances[row].iter().zip(wanted).zip(self.volts);
            let change: f64 = by_voltage.map(|((slope, to), from)| slope * (to - from)).sum();
            self.patience(wanted) * (self.currents[row] + change).abs().max(FREE_CURRENT)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_memory_survives_its_storage() {
        let numbers: [f64; MEMORY] = std::array::from_fn(|at| at as f64);
        assert_eq!(Memory::from_array(numbers).to_array(), numbers);
    }
}
