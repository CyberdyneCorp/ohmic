//! What a machine exchanges with the analog half of its module: numbers.

use ohmic_veriloga::UNKNOWN;

use crate::open;

use super::{Machine, State};
use crate::bits::Bits;
use crate::design::{Design, Heard};

impl Machine {
    /// Gives the numbers of the analog half, in the order of [`Design::heard`]. The next
    /// [`Machine::start`] or [`Machine::run`] sees them. Returns whether that is worth a run: a
    /// number has changed that something waits for or that belongs into a file of `$dumpvars`.
    pub fn hear(&mut self, numbers: &[f64]) -> bool {
        let links = self.design.heard.iter().zip(&self.heard).zip(numbers);
        let is_awaited = links.filter(|((_, old), new)| old != new).any(|((link, _), _)| {
            let has_watch = !self.design.signal(link.signal).watches.is_empty();
            has_watch || self.state.dump.watches(link.signal)
        });
        self.heard.clear();
        self.heard.extend_from_slice(numbers);
        is_awaited
    }

    /// Whether these numbers are the same as before.
    #[must_use]
    pub fn has_heard(&self, numbers: &[f64]) -> bool {
        self.heard == numbers
    }

    /// The numbers for the analog half, in the order of [`Design::told`].
    pub fn tell(&mut self, numbers: &mut Vec<f64>) {
        let design = &*self.design;
        numbers.clear();
        for link in &design.told {
            let bits = self.state.eval(design, link.value);
            numbers.push(match link.is_real {
                true => Some(bits.to_real())
                    .filter(|value| !open::is_neither(*value))
                    .unwrap_or(UNKNOWN),
                false => bits.to_f64(design.expr(link.value).signed).unwrap_or(UNKNOWN),
            });
        }
    }
}

impl State {
    /// Takes the numbers of the analog half: values, or those that count events.
    pub(super) fn set_heard(&mut self, design: &Design, heard: &[f64], events: bool) {
        let links = design.heard.iter().zip(heard);
        for (Heard { signal, start, width, is_real, .. }, number) in
            links.filter(|(link, _)| link.is_event == events)
        {
            let bits = if *is_real { Bits::real(*number) } else { Bits::from_f64(*width, *number) };
            self.write(design, *signal, *start, &bits);
        }
    }

    /// Wakes the processes that wait for values of the analog half, which begin with zero.
    pub(super) fn notify_heard(&mut self, design: &Design) {
        for link in design.heard.iter().filter(|link| !link.is_event) {
            let changed = self.store.change_from_zero(design.signal(link.signal));
            if !changed.is_empty() {
                self.notify(design, link.signal, &changed, true);
            }
        }
    }
}
