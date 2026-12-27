//! Lines whose impedance, delay and losses may follow the frequency.
//!
//! With the impedance `Z`, the delay `T` and the loss `a` in nepers, a line is at
//! each frequency one with `R / L = G / C`: `R = a Z`, `L = Z T`, `G = a / Z` and
//! `C = T / Z`. Such a line sends every wave with the same loss and delay, so that
//! [`Telegraph`] has its equations and its noise.

use std::fmt::Debug;
use std::sync::Arc;

use ohmic_base::{DriveSlot, Unknown};
use ohmic_device::{Layout, Options};

use super::growth::Growth;
use super::law::Telegraph;
use super::tuning::Tuning;
use super::{Line, Memory, thread, wiring};

/// A wave from one end of a line to the other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Wave {
    /// In ohms.
    pub(crate) impedance: f64,
    /// In seconds.
    pub(crate) delay: f64,
    /// In nepers.
    pub(crate) loss: f64,
}

impl Wave {
    pub(super) fn law(&self) -> Telegraph {
        let Self { impedance, delay, loss } = *self;
        Telegraph {
            resistance: loss * impedance,
            inductance: delay * impedance,
            conductance: loss / impedance,
            capacitance: delay / impedance,
            growth: Growth::NONE,
        }
    }
}

/// What carries a wave that depends on the frequency.
pub(crate) trait Guide: Debug + Send + Sync {
    /// The wave at a frequency above zero.
    fn wave(&self, frequency: f64) -> Wave;
    /// The wave at the lowest frequencies, without losses.
    fn at_rest(&self) -> Wave;
}

/// One conductor, or one of the two modes of a pair.
#[derive(Clone, Debug)]
pub(crate) enum Mode {
    /// The same at every frequency and over time.
    Steady(Wave),
    /// The guide for small signals. Over time it is the wave at rest, or a wire.
    Guided {
        guide: Arc<dyn Guide>,
        /// Whether waves take time.
        has_delay: bool,
    },
}

/// Builds a line with one mode between two pairs of nodes, or with an even and an
/// odd mode between four: the near and far end of the first conductor, then those
/// of the second one.
pub(crate) fn guided(
    (name, ends): (&str, &[[Unknown; 2]]),
    modes: Vec<Mode>,
    layout: &mut dyn Layout,
    options: &Options,
    mut drive: impl FnMut(&mut dyn Layout) -> DriveSlot,
) -> (Line, Vec<Memory>) {
    let wiring = match *ends {
        [near, far, second_near, second_far] => {
            wiring::pair(layout, name, [near, far, second_near, second_far])
        }
        _ => wiring::single(layout, name, ends.as_flattened(), 1.0),
    };
    let (mut threads, mut memories) = (Vec::new(), Vec::new());
    for (mode, strand) in modes.into_iter().zip(&wiring.strands) {
        let (wave, guide, has_delay) = match mode {
            Mode::Steady(wave) => (wave, None, true),
            Mode::Guided { guide, has_delay } => (guide.at_rest(), Some(guide), has_delay),
        };
        let law = wave.law();
        if has_delay {
            let (built, memory) = thread(layout, options, &mut drive, &law, [strand], None);
            threads.extend(built.into_iter().map(|thread| thread.guided(guide.clone())));
            memories.extend(memory);
        } else {
            threads.push(super::Thread::new(layout, &law, strand, None).guided(guide));
        }
    }
    (Line::new((name, 1.0), wiring, threads, None, Tuning::none()), memories)
}
