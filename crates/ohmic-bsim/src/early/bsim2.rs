//! The channel of BSIM2.
//!
//! Derived from `b2eval.c` and `b2temp.c` of the University of California,
//! Berkeley (1988 Min-Chie Jeng, Hong J. Park, Thomas L. Quarles), and changed;
//! see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_models::kit::{Dual, Reader, device_error};

use super::card::{Conduction, at_least, at_most, scaled_table};
use crate::common::{Charges, InverseSize};

/// Limit of an exponent.
const LARGEST: f64 = 30.0;

/// Keeps a saturation voltage and a share above zero.
const LEAST: f64 = 1e-18;

scaled_table! {
    vfb = -1.0;
    phi = 0.75;
    k1 = 0.8;
    k2 = 0.0;
    eta0 = 0.0;
    etab = 0.0;
    mu0b = 0.0;
    mus0 = 500.0;
    musb = 0.0;
    mu20 = 1.5;
    mu2b = 0.0;
    mu2g = 0.0;
    mu30 = 10.0;
    mu3b = 0.0;
    mu3g = 0.0;
    mu40 = 0.0;
    mu4b = 0.0;
    mu4g = 0.0;
    ua0 = 0.2;
    uab = 0.0;
    ub0 = 0.0;
    ubb = 0.0;
    u10 = 0.1;
    u1b = 0.0;
    u1d = 0.0;
    n0 = 1.4;
    nb = 0.5;
    nd = 0.0;
    vof0 = 1.8;
    vofb = 0.0;
    vofd = 0.0;
    ai0 = 0.0;
    aib = 0.0;
    bi0 = 0.0;
    bib = 0.0;
    vghigh = 0.2;
    vglow = -0.15;
}

/// What a card says about the channel.
#[derive(Clone, Debug)]
pub(super) struct Card {
    scales: Scales,
    /// Mobility without field in cm^2/Vs: `mu0`.
    mobility: f64,
    supplies: Supplies,
    /// `kT/q` in volts.
    thermal: f64,
}

/// The largest voltages that the parameters were made for: `vdd`, `vgg`, `vbb`.
#[derive(Clone, Copy, Debug)]
struct Supplies {
    drain: f64,
    gate: f64,
    bulk: f64,
}

/// The channel of one size.
#[derive(Clone, Copy, Debug)]
pub(super) struct Channel {
    p: Sized,
    /// Factor of the current without field in A/V^2.
    gain: f64,
    supplies: Supplies,
    thermal: f64,
    /// Capacitance of the oxide in farads.
    oxide: f64,
}

/// The voltages, none beyond twice its supply, and what follows from them.
struct Bias {
    vgs: Dual<3>,
    vds: Dual<3>,
    vbs: Dual<3>,
    /// Voltage over the depleted layer and its root.
    depletion: Dual<3>,
    root: Dual<3>,
    threshold: Dual<3>,
    /// Gate voltage above the threshold.
    drive: Dual<3>,
    /// Factor of the charge under the channel.
    factor: Dual<3>,
}

/// How the channel starts below and near the threshold.
struct Onset {
    /// Emission coefficient times `kT/q`, in volts.
    scale: Dual<3>,
    /// `1 - exp(-vds / Vt)`.
    by_drain: Dual<3>,
}

/// How fields slow the carriers.
struct Slowing {
    /// The factor by the gate.
    by_gate: Dual<3>,
    /// The factor in saturation.
    in_saturation: Dual<3>,
    saturation: Dual<3>,
}

impl Card {
    pub(super) fn read(r: &mut Reader<'_>) -> SimResult<Self> {
        Ok(Self {
            scales: Scales::read(r)?,
            mobility: r.or(&["mu0"], 400.0)?,
            supplies: Supplies {
                drain: r.magnitude(&["vdd"], 5.0)?,
                gate: r.magnitude(&["vgg"], 5.0)?,
                bulk: r.or(&["vbb"], 5.0)?,
            },
            // As rounded in the original.
            thermal: 8.625e-5 * (r.or(&["temp"], 27.0)? + 273.0),
        })
    }

    /// Whether any usual voltage of the bulk is replaced.
    pub(super) fn hides_the_bulk(&self) -> bool {
        self.supplies.bulk >= 0.0
    }

    /// `gain` turns a mobility into A/V^2.
    pub(super) fn sized(
        &self,
        name: &str,
        inverse: InverseSize,
        gain: f64,
        oxide: f64,
    ) -> SimResult<Channel> {
        let mut p = self.scales.sized(inverse);
        if p.phi <= 0.0 {
            let message = format!("`phi` is {} V for this size and must be above zero", p.phi);
            return Err(device_error(name, message));
        }
        p.mus0 = p.mus0.max(1.01 * self.mobility);
        let bulk = self.supplies.bulk;
        let rise = p.mus0 - self.mobility - p.mu0b * bulk;
        if -p.musb * bulk > rise {
            p.musb = -rise / bulk;
        }
        p.n0 = p.n0.max(0.0);
        for mobility in [
            &mut p.mu0b,
            &mut p.mus0,
            &mut p.musb,
            &mut p.mu30,
            &mut p.mu3b,
            &mut p.mu3g,
            &mut p.mu40,
            &mut p.mu4b,
            &mut p.mu4g,
        ] {
            *mobility *= gain;
        }
        Ok(Channel {
            p,
            gain: self.mobility * gain,
            supplies: self.supplies,
            thermal: self.thermal,
            oxide,
        })
    }
}

impl Channel {
    fn bias(&self, at: [f64; 3]) -> Bias {
        let (p, supplies) = (&self.p, &self.supplies);
        let [vgs, vds, vbs] = Dual::variables(at);
        let vgs = at_most(vgs, 2.0 * supplies.gate);
        let vds = at_most(vds, 2.0 * supplies.drain);
        let vbs = at_least(vbs, 2.0 * supplies.bulk);
        let (depletion, root) = if vbs.value <= 0.0 {
            let depletion = p.phi - vbs;
            (depletion, depletion.sqrt())
        } else {
            let whole = vbs + p.phi;
            ((p.phi * p.phi) / whole, (p.phi * p.phi.sqrt()) / (vbs * 0.5 + p.phi))
        };
        let eta = vbs * p.etab + p.eta0;
        let threshold = root * p.k1 - depletion * p.k2 - eta * vds + (p.vfb + p.phi);
        let g = 1.0 - (depletion * 0.8364 + 1.744).recip();
        let factor = g * (0.5 * p.k1) / root + 1.0;
        Bias { vgs, vds, vbs, depletion, root, threshold, drive: vgs - threshold, factor }
    }

    /// Whether the channel is off or weak: where `n0` is zero it never is.
    fn is_weak(&self, bias: &Bias) -> bool {
        self.p.n0 > 0.0 && bias.drive.value <= self.p.vglow
    }

    /// Current, threshold and saturation.
    pub(super) fn conduct(&self, at: [f64; 3]) -> Conduction {
        let p = &self.p;
        let bias = self.bias(at);
        let (threshold, vds) = (bias.threshold, bias.vds);
        let onset = self.onset(&bias);
        let effective = if p.n0 == 0.0 || bias.drive.value >= p.vghigh {
            bias.drive
        } else {
            self.effective(&bias, &onset)
        };
        if effective.value <= 0.0 {
            let none = Dual::constant(0.0);
            return Conduction { current: none, threshold, saturation: none };
        }
        let slowing = self.slowing(&bias, effective);
        let saturation = slowing.saturation;
        let gain = self.gain(&bias, saturation);
        let current = if self.is_weak(&bias) {
            let start = self.start(&bias, &onset, bias.drive).square();
            gain * (self.thermal * self.thermal)
                * start
                * onset.by_drain
                * self.impact(&bias, saturation)
        } else if vds.value <= saturation.value {
            let from_end = vds / saturation - 1.0;
            let along = by_bulk(&bias, p.u10, p.u1b) * (1.0 - from_end.square() * p.u1d);
            let slowed = at_least(slowing.by_gate + along * vds, 0.5);
            gain * (effective - bias.factor * vds * 0.5) * vds / slowed
        } else {
            gain * effective.square() * 0.5
                / (bias.factor * slowing.in_saturation * slowing.by_gate)
                * self.impact(&bias, saturation)
        };
        Conduction { current: at_least(current, 0.0), threshold, saturation }
    }

    fn onset(&self, bias: &Bias) -> Onset {
        let p = &self.p;
        let coefficient = p.nb / bias.root + bias.vds * p.nd + p.n0;
        let exponent = at_least(bias.vds / -self.thermal, -LARGEST);
        Onset {
            // No less than what keeps the exponents finite.
            scale: at_least(coefficient, 0.01) * self.thermal,
            by_drain: at_least(1.0 - exponent.exp(), LEAST),
        }
    }

    /// The root of the relative current below the threshold at this `drive`.
    fn start(&self, bias: &Bias, onset: &Onset, drive: Dual<3>) -> Dual<3> {
        let p = &self.p;
        let offset = bias.vbs * p.vofb + bias.vds * p.vofd + p.vof0;
        (offset * 0.5 + at_least(drive / (onset.scale * 2.0), -LARGEST)).exp()
    }

    /// The gate voltage that would give the same current above the threshold: an
    /// exponential up to `vglow`, and a cubic from there to `vghigh`.
    fn effective(&self, bias: &Bias, onset: &Onset) -> Dual<3> {
        let [low, high] = [self.p.vglow, self.p.vghigh];
        let weak = |drive| {
            (bias.factor * onset.by_drain * 2.0).sqrt()
                * self.thermal
                * self.start(bias, onset, drive)
        };
        if bias.drive.value <= low {
            return weak(bias.drive);
        }
        // Value and slope at both ends.
        let first = weak(Dual::constant(low));
        let slope = first / (onset.scale * 2.0);
        let width = high - low;
        let place = (bias.drive - low) / width;
        let back = 1.0 - place;
        let ends = first * back.square() * (place * 2.0 + 1.0)
            + place.square() * (3.0 - place * 2.0) * high;
        ends + (slope * back - place) * place * back * width
    }

    fn slowing(&self, bias: &Bias, effective: Dual<3>) -> Slowing {
        let p = &self.p;
        let [first, second] = [by_bulk(bias, p.ua0, p.uab), by_bulk(bias, p.ub0, p.ubb)];
        let by_gate = at_least(effective * (first + effective * second) + 1.0, 0.2);
        let along = by_bulk(bias, p.u10, p.u1b);
        let velocity = along * effective / (bias.factor * by_gate);
        // A negative `u1` could make the root imaginary.
        let root = at_least(velocity * 2.0 + 1.0, LEAST).sqrt();
        let in_saturation = (velocity + root + 1.0) * 0.5;
        let saturation = effective / (bias.factor * in_saturation.sqrt());
        Slowing { by_gate, in_saturation, saturation: at_least(saturation, LEAST) }
    }

    /// The factor of the current at this drain voltage.
    fn gain(&self, bias: &Bias, saturation: Dual<3>) -> Dual<3> {
        let p = &self.p;
        let supply = self.supplies.drain;
        let at_zero = by_bulk(bias, self.gain, p.mu0b);
        let at_supply = by_bulk(bias, p.mus0, p.musb);
        let rate = by_bulk(bias, p.mu20, p.mu2b) + bias.vgs * p.mu2g;
        let linear = by_bulk(bias, p.mu30, p.mu3b) + bias.vgs * p.mu3g;
        let square = by_bulk(bias, p.mu40, p.mu4b) + bias.vgs * p.mu4g;
        let step = at_supply - (at_zero + (linear - square * supply) * supply);
        let share = at_most(bias.vds * rate / saturation, LARGEST);
        let tanh = share.value.tanh();
        at_zero
            + step * share.chain(tanh, 1.0 - tanh * tanh)
            + bias.vds * (linear - square * bias.vds)
    }

    /// The factor by carriers that hit others near the drain.
    fn impact(&self, bias: &Bias, saturation: Dual<3>) -> Dual<3> {
        let p = &self.p;
        let excess = bias.vds - saturation;
        if p.ai0 == 0.0 || excess.value <= 0.0 {
            return Dual::constant(1.0);
        }
        let rate = at_most(by_bulk(bias, p.bi0, p.bib) / excess, LARGEST);
        (-rate).exp() * by_bulk(bias, p.ai0, p.aib) + 1.0
    }

    /// The charges. In saturation the drain has 40 % of the channel.
    pub(super) fn charges(&self, at: [f64; 3]) -> Charges {
        let (p, oxide) = (&self.p, self.oxide);
        let bias = self.bias(at);
        let bulk = if bias.vbs.value < 0.0 { bias.vbs } else { p.phi - bias.depletion };
        let over_flat = bias.vgs - bulk - p.vfb;
        if over_flat.value <= 0.0 {
            return Charges::below(over_flat * oxide, over_flat * -oxide);
        }
        let drive = bias.drive;
        let under = over_flat - drive;
        if drive.value <= 0.0 {
            let share = over_flat / under;
            let gate = over_flat * (1.0 - share * (1.0 - share / 3.0)) * oxide;
            return Charges::below(gate, -gate);
        }
        let depleted = under * (oxide / 3.0);
        let saturation = self.slowing(&bias, drive).saturation;
        // Density at the drain, seen as a voltage.
        let end = if bias.vds.value >= saturation.value {
            Dual::constant(0.0)
        } else {
            drive * (1.0 - bias.vds / saturation)
        };
        let sum = drive + end;
        let [near, far] = [drive / sum, end / sum];
        let both = near * far * 0.2;
        Charges {
            gate: (sum - end * near) * (2.0 / 3.0 * oxide) + depleted,
            bulk: -depleted,
            drain: (end * 0.2 + drive * 0.8 + end * far + both * (end - drive)) * (-oxide / 3.0),
        }
    }
}

/// A parameter with a part that follows the voltage of the bulk.
fn by_bulk(bias: &Bias, base: f64, slope: f64) -> Dual<3> {
    bias.vbs * slope + base
}
