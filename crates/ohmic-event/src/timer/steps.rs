//! The past of `astate`, counted in time steps.

use std::collections::VecDeque;

use ohmic_base::DriveSlot;

use crate::bridge::Sense;

/// The last values of a quantity, one for each accepted time.
#[derive(Clone, Debug)]
pub(crate) struct Steps {
    input: Sense,
    /// The oldest first. It is the one to return.
    past: VecDeque<f64>,
    slot: DriveSlot,
}

impl Steps {
    /// Remembers at least one value.
    pub(crate) fn new(input: Sense, count: usize, slot: DriveSlot) -> Self {
        Self { input, past: vec![0.0; count].into(), slot }
    }

    /// Before time zero the input was what it is then.
    pub(super) fn begin(&mut self, x: &[f64]) {
        self.past.make_contiguous().fill(self.input.read(x));
    }

    pub(super) fn write(&self, drives: &mut [f64]) {
        super::set(drives, self.slot, self.past.front().copied().unwrap_or_default());
    }

    pub(super) fn accept(&mut self, x: &[f64]) {
        self.past.pop_front();
        self.past.push_back(self.input.read(x));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ohmic_base::Unknown;

    #[test]
    fn values_come_back_after_their_steps() {
        let input = Sense { plus: Unknown(1), minus: Unknown::GROUND };
        let mut steps = Steps::new(input, 2, DriveSlot(0));
        let mut drives = [0.0];
        steps.begin(&[0.0, 5.0]);
        for (now, earlier) in [(6.0, 5.0), (7.0, 5.0), (8.0, 6.0), (9.0, 7.0)] {
            steps.write(&mut drives);
            assert_eq!(drives, [earlier]);
            steps.accept(&[0.0, now]);
        }
    }
}
