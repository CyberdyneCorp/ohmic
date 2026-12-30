//! What one device adds, kept to be added later or once more.

use ohmic_base::{MatrixSlot, StateSlot, Unknown};

use crate::Stamps;
use crate::model::Aside;

/// Where a device adds or stores a number: the arrays of [`Stamps`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// In [`Stamps::f`].
    F(Unknown),
    /// In [`Stamps::q`].
    Q(Unknown),
    /// In [`Stamps::g`].
    G(MatrixSlot),
    /// In [`Stamps::c`].
    C(MatrixSlot),
    /// In [`Stamps::charges`], by position.
    Charge(u32),
    /// In [`Stamps::charge_slopes`], by position.
    Slope(u32),
    /// In [`Stamps::next_state`].
    State(StateSlot),
}

/// Everything that one evaluation of a device adds and stores, in its order. So devices can be
/// evaluated on several threads: added one device after the other, the sums have the same bits
/// as those of one thread.
#[derive(Clone, Debug, Default)]
pub struct Record {
    terms: Vec<(Place, f64)>,
    /// How many of them the present evaluation has written.
    written: usize,
    /// Whether one of them is in another place than in the evaluation before.
    has_moved: bool,
    limited: bool,
}

impl Record {
    /// Replaces the contents by what `eval` adds. Returns whether any of it goes to another
    /// place than the last time.
    pub fn take(&mut self, eval: impl FnOnce(&mut Stamps<'_>)) -> bool {
        self.written = 0;
        self.has_moved = false;
        let mut stamps = Stamps {
            f: &mut [],
            q: &mut [],
            g: &mut [],
            c: &mut [],
            charges: &mut [],
            charge_slopes: &mut [],
            next_state: &mut [],
            limited: false,
            aside: Some(Aside::Record(self)),
        };
        eval(&mut stamps);
        let limited = stamps.limited;
        self.limited = limited;
        self.has_moved |= self.written != self.terms.len();
        self.terms.truncate(self.written);
        self.has_moved
    }

    /// The record of a device that did not evaluate itself away from the guess, from its
    /// [`terms`](Self::terms).
    #[must_use]
    pub const fn from_terms(terms: Vec<(Place, f64)>) -> Self {
        Self { terms, written: 0, has_moved: false, limited: false }
    }

    /// Whether the device evaluated itself away from the guess; see [`Stamps::limited`].
    #[must_use]
    pub const fn limited(&self) -> bool {
        self.limited
    }

    /// Every number with its place.
    #[must_use]
    pub fn terms(&self) -> &[(Place, f64)] {
        &self.terms
    }

    /// Adds and stores everything as the device would have.
    pub fn replay(&self, out: &mut Stamps<'_>) {
        for &(place, value) in &self.terms {
            match place {
                Place::F(row) => out.f[row.index()] += value,
                Place::Q(row) => out.q[row.index()] += value,
                Place::G(slot) => out.g[slot.index()] += value,
                Place::C(slot) => out.c[slot.index()] += value,
                Place::Charge(charge) => out.charges[charge as usize] = value,
                Place::Slope(slope) => out.charge_slopes[slope as usize] = value,
                Place::State(slot) => out.next_state[slot.index()] = value,
            }
        }
        out.limited |= self.limited;
    }

    pub(crate) fn push(&mut self, place: Place, value: f64) {
        match self.terms.get_mut(self.written) {
            Some(term) => {
                self.has_moved |= term.0 != place;
                *term = (place, value);
            }
            None => {
                self.has_moved = true;
                self.terms.push((place, value));
            }
        }
        self.written += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_does_what_the_device_would_have_done() {
        let act = |out: &mut Stamps<'_>| {
            for value in [0.1, 0.2, 0.3] {
                out.add_f(Unknown(1), value);
                out.add_q(Unknown(1), 2.0 * value);
                out.add_g(MatrixSlot(0), 3.0 * value);
                out.add_c(MatrixSlot(1), 4.0 * value);
            }
            out.store(crate::ChargeSlot { charge: 0, slope: 1 }, 5.0, &[6.0, 7.0]);
            out.save(StateSlot(0), 8.0);
            out.limited = true;
        };
        let results = |act: &dyn Fn(&mut Stamps<'_>)| {
            let mut arrays = [(); 7].map(|()| vec![1.0; 3]);
            let [f, q, g, c, charges, charge_slopes, next_state] = &mut arrays;
            let mut stamps = Stamps {
                f,
                q,
                g,
                c,
                charges,
                charge_slopes,
                next_state,
                limited: false,
                aside: None,
            };
            act(&mut stamps);
            let limited = stamps.limited;
            (arrays, limited)
        };
        let mut record = Record::default();
        assert!(record.take(act));
        assert_eq!(results(&|out| record.replay(out)), results(&act));
        assert!(!record.take(act), "every number has the place it had");
        assert!(record.take(|out| out.add_f(Unknown(1), 1.0)));
        assert_eq!(record.terms(), [(Place::F(Unknown(1)), 1.0)]);
        assert!(!record.limited());
    }
}
