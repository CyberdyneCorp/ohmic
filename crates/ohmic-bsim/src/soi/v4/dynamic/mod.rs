//! BSIMDD 2.1 and BSIMFD 2.1, for dynamically and fully depleted films:
//! `level` 56 and 55.
//!
//! The channel, the overlaps and what depends on the size and the temperature
//! are those of BSIMSOI 4.4 with some parameters left out. These files have
//! what differs: the potential of the body, its currents and its charges.

mod card;
mod charge;
mod film;
mod leakage;
mod model;
mod parameters;

pub(in crate::soi) use model::Model;
