//! What one device adds, kept to be added later or once more.

use ohmic_base::{MatrixSlot, StateSlot, Unknown};

use crate::{ChargeSlot, Stamps};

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
    /// Replaces the contents by what `write` adds. Returns whether any of it goes to another
    /// place than the last time.
    pub fn take(&mut self, write: impl FnOnce(&mut Self)) -> bool {
        self.begin();
        write(self);
        self.end()
    }

    /// Begins to replace the contents: what follows until [`end`](Self::end) is new.
    pub const fn begin(&mut self) {
        self.written = 0;
        self.has_moved = false;
        self.limited = false;
    }

    /// Ends what [`begin`](Self::begin) began. Returns the same as [`take`](Self::take).
    pub fn end(&mut self) -> bool {
        self.has_moved |= self.written != self.terms.len();
        self.terms.truncate(self.written);
        if self.has_moved {
            // The places seldom move, and a circuit has a record for each transistor.
            self.terms.shrink_to_fit();
        }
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

    /// Writes a number down.
    fn push(&mut self, place: Place, value: f64) {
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

/// Where a slow device puts its contributions: a [`Record`], or [`Stamps`], whose methods have the
/// same names.
pub trait Sink {
    /// Adds to the static part of an equation.
    fn add_f(&mut self, row: Unknown, value: f64);
    /// Adds to the charge part of an equation.
    fn add_q(&mut self, row: Unknown, value: f64);
    /// Adds to a derivative of `f`.
    fn add_g(&mut self, slot: MatrixSlot, value: f64);
    /// Adds to a derivative of `q`.
    fn add_c(&mut self, slot: MatrixSlot, value: f64);
    /// Reports a stored charge and its derivatives; see [`Stamps::store`].
    fn store(&mut self, slot: ChargeSlot, value: f64, slopes: &[f64]);
    /// Saves a state value for the next iteration.
    fn save(&mut self, slot: StateSlot, value: f64);
    /// Says whether the device evaluated itself away from the guess; see [`Stamps::limited`].
    fn limit(&mut self, is_limited: bool);
    /// Lets `act` use the arrays themselves, for code that adds much at once. Returns whether
    /// there are any.
    fn with_stamps(&mut self, act: impl FnOnce(&mut Stamps<'_>)) -> bool;
}

impl Sink for Stamps<'_> {
    fn add_f(&mut self, row: Unknown, value: f64) {
        Stamps::add_f(self, row, value);
    }
    fn add_q(&mut self, row: Unknown, value: f64) {
        Stamps::add_q(self, row, value);
    }
    fn add_g(&mut self, slot: MatrixSlot, value: f64) {
        Stamps::add_g(self, slot, value);
    }
    fn add_c(&mut self, slot: MatrixSlot, value: f64) {
        Stamps::add_c(self, slot, value);
    }
    fn store(&mut self, slot: ChargeSlot, value: f64, slopes: &[f64]) {
        Stamps::store(self, slot, value, slopes);
    }
    fn save(&mut self, slot: StateSlot, value: f64) {
        Stamps::save(self, slot, value);
    }
    fn limit(&mut self, is_limited: bool) {
        self.limited |= is_limited;
    }
    fn with_stamps(&mut self, act: impl FnOnce(&mut Stamps<'_>)) -> bool {
        act(self);
        true
    }
}

impl Sink for Record {
    fn add_f(&mut self, row: Unknown, value: f64) {
        self.push(Place::F(row), value);
    }
    fn add_q(&mut self, row: Unknown, value: f64) {
        self.push(Place::Q(row), value);
    }
    fn add_g(&mut self, slot: MatrixSlot, value: f64) {
        self.push(Place::G(slot), value);
    }
    fn add_c(&mut self, slot: MatrixSlot, value: f64) {
        self.push(Place::C(slot), value);
    }
    fn store(&mut self, slot: ChargeSlot, value: f64, slopes: &[f64]) {
        self.push(Place::Charge(slot.charge), value);
        for (place, &slope) in (slot.slope..).zip(slopes) {
            self.push(Place::Slope(place), slope);
        }
    }
    fn save(&mut self, slot: StateSlot, value: f64) {
        self.push(Place::State(slot), value);
    }
    fn limit(&mut self, is_limited: bool) {
        self.limited |= is_limited;
    }
    fn with_stamps(&mut self, _act: impl FnOnce(&mut Stamps<'_>)) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(out: &mut impl Sink) {
        for value in [0.1, 0.2, 0.3] {
            out.add_f(Unknown(1), value);
            out.add_q(Unknown(1), 2.0 * value);
            out.add_g(MatrixSlot(0), 3.0 * value);
            out.add_c(MatrixSlot(1), 4.0 * value);
        }
        out.store(ChargeSlot { charge: 0, slope: 1 }, 5.0, &[6.0, 7.0]);
        out.save(StateSlot(0), 8.0);
        out.limit(true);
    }

    fn results(act: impl Fn(&mut Stamps<'_>)) -> ([Vec<f64>; 7], bool) {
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
            details: None,
        };
        act(&mut stamps);
        let limited = stamps.limited;
        (arrays, limited)
    }

    #[test]
    fn a_record_does_what_the_device_would_have_done() {
        let mut record = Record::default();
        assert!(record.take(act));
        assert_eq!(results(|out| record.replay(out)), results(|out| act(out)));
        assert!(!record.take(act), "every number has the place it had");
        assert!(record.take(|record| record.add_f(Unknown(1), 1.0)));
        assert_eq!(record.terms(), [(Place::F(Unknown(1)), 1.0)]);
        assert!(!record.limited());
    }
}
