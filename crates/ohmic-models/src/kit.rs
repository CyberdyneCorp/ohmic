//! What a crate with more transistor models builds on: the same dual numbers,
//! parameter rules, limiting and stamping as the models here.

pub use crate::build::{Shared, note_ignored, note_unread, push, terminals};
pub use crate::dual::Dual;
pub use crate::junction::Depletion;
pub use crate::notes::{Notes, Told};
pub use crate::params::{Reader, above_zero, device_error, finite, not_negative, required_card};
pub use crate::physics::{
    BOLTZMANN, CELSIUS, CHARGE, Heating, InstanceTemperature, thermal_voltage,
};
pub use crate::stamp::{Bias, Conductance, Controls, Flow, NoiseList, Series, report};
pub use crate::star::{Star, Totals};
pub use crate::transistor::{
    Adjustable, Channel, Field, InitialVoltages, Junctions, magnitude, switch,
};
pub use crate::tune::{Written, multiplier, same_nodes};
pub use crate::web::Web;
