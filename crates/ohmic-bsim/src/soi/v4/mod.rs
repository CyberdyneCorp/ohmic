//! BSIMSOI 4.4: `level` 10 or 58.

mod card;
mod channel;
mod charge;
mod dynamic;
mod eot;
mod film;
mod fixed;
mod leakage;
mod model;
mod noise;
mod older;
mod parameters;
mod size;
mod thermal;
mod threshold;
mod tunnel;

pub(super) use dynamic::Model as Dynamic;
pub(super) use model::Model;
