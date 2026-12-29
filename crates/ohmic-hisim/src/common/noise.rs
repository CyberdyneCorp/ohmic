//! Noise of the channel.
//!
//! Derived from `hsm2eval.c` of HiSIM2 2.8.0 of Hiroshima University and STARC,
//! and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::constants::{CHARGE, ROUNDING};
use super::inversion::slowing;
use super::maths::beyond;

/// The noise of one transistor, without its multiplier.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Noise {
    /// Density of the flicker noise at 1 Hz in A²/Hz.
    pub(crate) flicker: f64,
    /// Conductance in siemens with the thermal noise of the channel.
    pub(crate) thermal: f64,
    pub(crate) induced: Option<Induced>,
}

/// The noise that the channel induces in the gate.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Induced {
    /// Factor of the square of the capacitance from gate to source.
    pub(crate) factor: f64,
    /// Capacitance in farads that is needed for it.
    pub(crate) least: f64,
    /// Correlation with the noise of the channel.
    pub(crate) correlation: f64,
}

/// The channel at one bias, in SI units.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Carriers {
    /// Thermal voltage.
    pub(crate) volts: f64,
    pub(crate) oxide: f64,
    pub(crate) width: f64,
    /// Length with and without the part that is pinched off.
    pub(crate) whole_length: f64,
    pub(crate) length: f64,
    /// Charge at the source, and the volts that it makes across the oxide.
    pub(crate) at_source: f64,
    pub(crate) overdrive: f64,
    /// Voltages from the bulk to the source, and along the channel.
    pub(crate) across: f64,
    pub(crate) along: f64,
    /// Mean charge that makes noise.
    pub(crate) noisy: f64,
    pub(crate) drift: f64,
    pub(crate) pinch: f64,
    /// At a low field and here.
    pub(crate) mobility: [f64; 2],
    pub(crate) field: f64,
    pub(crate) current: f64,
    /// Voltage of the drain.
    pub(crate) drain: f64,
    /// Velocity in m/s at which the thermal noise takes the carriers as saturated.
    pub(crate) saturated: f64,
}

impl Carriers {
    /// Density of the flicker noise at 1 Hz in A²/Hz, for the parameters `cit`,
    /// `nfalp` and `nftrp`.
    pub(crate) fn flicker(&self, cit: f64, nfalp: f64, nftrp: f64) -> f64 {
        let traps = (self.oxide + self.at_source / self.across + cit) * self.volts / CHARGE;
        let source = self.at_source / CHARGE;
        let mobile = self.whole_length * self.noisy;
        let drain = 2.0 * mobile / CHARGE / self.length - source;
        let scattered = nfalp * self.field * self.mobility[1];
        let by_both = if drain == source {
            1.0 / (source + traps)
        } else {
            ((drain + traps) / (source + traps)).ln() / (drain - source)
        };
        let sum = 1.0 / (source + traps) / (drain + traps)
            + 2.0 * scattered * by_both
            + scattered * scattered;
        let area = self.length / self.volts * self.width;
        self.current.powi(2) * nftrp / area * sum
    }

    /// The conductance with the thermal noise of the channel, and the mobility at
    /// the drain.
    pub(crate) fn thermal(&self, bb: f64) -> (f64, f64) {
        let [low, here] = self.mobility;
        let length = self.length;
        let along = self.along / length;
        let speed = low * along / self.saturated;
        let at_drain = if bb == 1.0 || bb == 2.0 {
            low / slowing(Dual::<0>::constant(speed), bb).value
        } else {
            // The original raises the field here in place of the speed.
            low * (1.0 + speed * along.max(0.0).powf(bb - 1.0)).powf(-1.0 / bb)
        };
        let mean = 0.5 * (here + at_drain);
        let x = self.pinch;
        let sum = (1.0 + 3.0 * x + 6.0 * x * x) * at_drain * at_drain
            + (3.0 + 4.0 * x + 3.0 * x * x) * at_drain * here
            + (6.0 + 3.0 * x + x * x) * here * here;
        let charge = self.oxide * self.overdrive;
        (self.width * charge * here * sum / (15.0 * length * (1.0 + x) * mean * mean), at_drain)
    }

    /// The noise in the gate for the results of [`Self::thermal`].
    pub(crate) fn induced(&self, thermal: f64, at_drain: f64) -> Option<Induced> {
        const BEND: f64 = 1e-3;
        let volts = self.volts;
        let overdrive = self.overdrive;
        let oxide = self.oxide;
        let square = overdrive * overdrive;
        let source = beyond(square, BEND);
        let drain = beyond(square - 2.0 * volts / oxide * self.drift, BEND);
        let difference = source - drain;
        if self.at_source < ROUNDING || difference < ROUNDING {
            return None;
        }
        let root = drain.sqrt();
        let sum = overdrive + root;
        let mixed = 42.0 * source * drain
            + 4.0 * (source * source + drain * drain)
            + 20.0 * root * overdrive * (source + drain);
        let conductance = self.width / self.length * self.mobility[1] * oxide;
        let gamma = thermal / (conductance * overdrive);
        let correlation = 15.0_f64.sqrt() * difference * (source + 4.0 * overdrive * root + drain)
            / (6.0 * sum * (gamma * sum * overdrive * mixed).sqrt());
        let [low, here] = self.mobility;
        let slowed = if self.drain > ROUNDING {
            let first = low / here;
            let by_drain = (low / at_drain - first) / self.drain;
            first + 2.0 / 3.0 * by_drain * (source + overdrive * root + drain) / sum
        } else {
            low / at_drain
        };
        let factor = 16.0 / 135.0 * CHARGE * volts / conductance * mixed / sum.powi(5) * slowed;
        Some(Induced {
            factor,
            least: 1e-6 * oxide * self.width * self.whole_length,
            correlation: if factor >= 0.0 { correlation } else { 0.0 },
        })
    }
}
