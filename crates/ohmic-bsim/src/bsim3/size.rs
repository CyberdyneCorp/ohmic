//! What follows from the card, the size and the temperature, once for each transistor.
//!
//! Derived from `b3temp.c` of BSIM3 3.0 to 3.3.0 of the UC Berkeley BSIM
//! Research Group, and changed; see `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_models::kit::{Dual, Heating, device_error};

use super::card::{Card, Shrink};
use super::checks;
use super::parameters::Sized;
use crate::common::constants::{BOLTZMANN_VOLTAGE, CHARGE, OXIDE, SILICON};
use crate::common::{Channel, InverseSize, LARGEST_EXPONENT, Polysilicon, SMALLEST};
use crate::version::Bsim3;

/// Temperature that the intrinsic carrier density refers to, in kelvin.
const REFERENCE: f64 = 300.15;

/// A channel of one size at one temperature. Lengths are in metres.
#[derive(Clone, Copy, Debug)]
pub(super) struct Size {
    /// Parameters for this size. Those with a law of temperature are at the
    /// device temperature.
    pub(super) p: Sized,
    /// Effective length and width, for the current and for the charge.
    pub(super) length: f64,
    pub(super) width: f64,
    pub(super) charge_length: f64,
    pub(super) charge_width: f64,
    /// `kT/q` in volts.
    pub(super) thermal: f64,
    /// Temperature by that of the parameters, minus 1.
    pub(super) rise: f64,
    /// Capacitance of the oxide in F/m^2, and its thickness.
    pub(super) oxide_capacitance: f64,
    pub(super) oxide: f64,
    /// Threshold without bias as the card gives it, for a positive gate voltage.
    pub(super) threshold: f64,
    /// Flat-band voltage, and that without bias which the charges use.
    pub(super) flat_band: f64,
    pub(super) flat_band_at_rest: f64,
    /// Surface potential in inversion and its root.
    pub(super) surface: f64,
    pub(super) root_surface: f64,
    /// Built-in potential of drain and source above the surface potential.
    pub(super) barrier: f64,
    /// Depth of the depletion layer without bias.
    pub(super) depletion: f64,
    /// Capacitance of that layer in F/m^2.
    pub(super) depletion_capacitance: f64,
    /// Debye length by 3.
    pub(super) debye: f64,
    /// Length over which the field at the drain falls.
    pub(super) field_length: f64,
    /// `sqrt(silicon / oxide * thickness)`.
    pub(super) characteristic: f64,
    /// `k1` and `k2` for this oxide.
    pub(super) k1: f64,
    pub(super) k2: f64,
    /// Lowest body voltage that counts.
    pub(super) lowest_body: f64,
    /// Shift of the threshold per volt of drain voltage, before `eta0`.
    pub(super) barrier_lowering: f64,
    /// The same for the output resistance.
    pub(super) output_lowering: f64,
    /// Mobility in m^2/Vs and saturation velocity in m/s.
    pub(super) mobility: f64,
    pub(super) velocity: f64,
    /// Resistance of the lightly doped ends in ohms.
    pub(super) series: f64,
    /// Factor of the bulk charge in the charge equations.
    pub(super) bulk_charge: f64,
    /// Overlap of the gate over source, drain and bulk in farads.
    pub(super) overlaps: [f64; 3],
}

impl Shrink {
    /// Reduction of the size at each side, for this drawn length and width.
    fn at(&self, length: f64, width: f64) -> f64 {
        let (l, w) = (length.powf(self.exponents[0]), width.powf(self.exponents[1]));
        self.offset + self.by_length / l + self.by_width / w + self.by_both / (l * w)
    }
}

/// Effective length and width, for the current and then for the charge.
fn effective_sizes(name: &str, card: &Card, channel: &Channel) -> SimResult<[f64; 4]> {
    let (length, width) = (channel.length * card.length_factor, channel.width);
    let [mask_length, mask_width] = card.mask;
    let sizes = [
        ("length", length + mask_length, &card.length),
        ("width", width + mask_width, &card.width),
        ("length for the charges", length + mask_length, &card.charge_length),
        ("width for the charges", width + mask_width, &card.charge_width),
    ];
    let mut effective = [0.0; 4];
    for (value, (what, drawn, shrink)) in effective.iter_mut().zip(sizes) {
        *value = drawn - 2.0 * shrink.at(length, width);
        if value.is_nan() || *value <= 0.0 {
            let message =
                format!("the effective channel {what} is {value:e} m; it must be positive");
            return Err(device_error(name, message));
        }
    }
    Ok(effective)
}

/// Band gap of silicon in electronvolts.
fn band_gap(kelvin: f64) -> f64 {
    1.16 - 7.02e-4 * kelvin * kelvin / (kelvin + 1108.0)
}

/// Intrinsic carriers in 1/cm^3.
fn intrinsic_density(kelvin: f64) -> f64 {
    let ratio = kelvin / REFERENCE;
    let gap = band_gap(kelvin) / (2.0 * BOLTZMANN_VOLTAGE * kelvin);
    1.45e10 * ratio * ratio.sqrt() * (21.556_598_1 - gap).exp()
}

/// Growth of the saturation current of a junction with this emission
/// coefficient and temperature exponent.
pub(super) fn saturation_growth(heating: Heating, emission: f64, exponent: f64) -> f64 {
    let Heating { nominal, actual } = heating;
    if nominal == actual {
        return 1.0;
    }
    let gap = |kelvin: f64| band_gap(kelvin) / (BOLTZMANN_VOLTAGE * kelvin);
    ((gap(nominal) - gap(actual) + exponent * (actual / nominal).ln()) / emission).exp()
}

/// `e + 2 e²` with `e = exp(x)`, for `x` below zero: how a short channel
/// lowers a barrier at its middle.
fn lowering(x: f64) -> f64 {
    let e = x.exp();
    e + 2.0 * e * e
}

/// The same with a least exponent.
fn bounded_lowering(x: f64) -> f64 {
    if x > -LARGEST_EXPONENT { lowering(x) } else { SMALLEST * (1.0 + 2.0 * SMALLEST) }
}

impl Size {
    /// Works out everything for the transistor `name`.
    pub(super) fn new(
        name: &str,
        card: &Card,
        channel: &Channel,
        heating: Heating,
    ) -> SimResult<Self> {
        let mut size = Self::as_given(name, card, channel, heating)?;
        checks::require_valid(name, card, &size)?;
        for correction in checks::corrections(card, &size) {
            (correction.apply)(&mut size);
        }
        size.set_doping(card, heating.nominal);
        size.set_body_effect(card);
        size.set_threshold(card);
        size.shift_threshold(card.polarity * channel.threshold_shift);
        Ok(size)
    }

    /// The parameters for this size and temperature, not checked yet and
    /// without what follows from the doping.
    pub(super) fn as_given(
        name: &str,
        card: &Card,
        channel: &Channel,
        heating: Heating,
    ) -> SimResult<Self> {
        let [length, width, charge_length, charge_width] = effective_sizes(name, card, channel)?;
        let mut p = card.scales.at(InverseSize::new(length, width, card.micrometres));
        let rise = heating.ratio() - 1.0;
        p.ua += p.ua1 * rise;
        p.ub += p.ub1 * rise;
        p.uc += p.uc1 * rise;
        let bulk_charge_length = if card.release < Bsim3::V3_2 { length } else { charge_length };
        let is_first = card.release == Bsim3::V3_0;
        // The card of 3.0 has converted it already.
        let mobility = if p.u0 > 1.0 && !is_first { p.u0 / 1e4 } else { p.u0 };
        let series = (p.rdsw + p.prt * rise) / (width * 1e6).powf(p.wr);
        Ok(Self {
            length,
            width,
            charge_length,
            charge_width,
            thermal: BOLTZMANN_VOLTAGE * heating.actual,
            rise,
            oxide_capacitance: card.oxide_capacitance(),
            oxide: card.oxide,
            characteristic: (SILICON / OXIDE * card.oxide).sqrt(),
            mobility: mobility * heating.ratio().powf(p.ute) * channel.mobility_factor,
            velocity: p.vsat - p.at * rise,
            series: if is_first { series.max(0.0) } else { series },
            bulk_charge: 1.0 + (p.clc / bulk_charge_length).powf(p.cle),
            overlaps: [
                (card.overlaps[0] + p.cf) * charge_width,
                (card.overlaps[1] + p.cf) * charge_width,
                card.overlaps[2] * charge_length,
            ],
            p,
            threshold: 0.0,
            flat_band: 0.0,
            flat_band_at_rest: 0.0,
            surface: 0.0,
            root_surface: 0.0,
            barrier: 0.0,
            depletion: 0.0,
            depletion_capacitance: 0.0,
            debye: 0.0,
            field_length: 0.0,
            k1: 0.0,
            k2: 0.0,
            lowest_body: 0.0,
            barrier_lowering: 0.0,
            output_lowering: 0.0,
        })
    }

    /// Potentials and lengths that follow from the doping. They are those at
    /// the temperature of the parameters.
    fn set_doping(&mut self, card: &Card, nominal: f64) {
        let p = &mut self.p;
        if !card.given.nch && card.given.gamma1 {
            let root = p.gamma1 * self.oxide_capacitance;
            p.nch = 3.021e22 * root * root;
        }
        let thermal = BOLTZMANN_VOLTAGE * nominal;
        let intrinsic = intrinsic_density(nominal);
        // In 1/m^3.
        let doping = p.nch * 1e6;
        self.surface = 2.0 * thermal * (p.nch / intrinsic).ln();
        self.root_surface = self.surface.sqrt();
        self.barrier = thermal * (1e20 * p.nch / (intrinsic * intrinsic)).ln() - self.surface;
        self.depletion = (2.0 * SILICON / (CHARGE * doping)).sqrt() * self.root_surface;
        self.depletion_capacitance = (CHARGE * SILICON * doping / 2.0 / self.surface).sqrt();
        self.debye = (SILICON * thermal / (CHARGE * doping)).sqrt() / 3.0;
        self.field_length = (3.0 * p.xj * self.oxide).sqrt();
        p.acde *= (p.nch / 2e16).powf(-0.25);
    }

    /// `k1`, `k2` and the lowest body voltage.
    fn set_body_effect(&mut self, card: &Card) {
        let (given, surface) = (&card.given, self.surface);
        let p = &mut self.p;
        p.vbm = -p.vbm.abs();
        // Of `k1` and `k2` one alone counts, with the default of the other.
        if !given.k1 && !given.k2 {
            let depleted = surface - 7.7348e-4 * p.nch * p.xt * p.xt;
            let vbx = -(if given.vbx { p.vbx } else { depleted }).abs();
            let by_doping = |doping: f64| 5.753e-12 * doping.sqrt() / self.oxide_capacitance;
            let gamma1 = if given.gamma1 { p.gamma1 } else { by_doping(p.nch) };
            let gamma2 = if given.gamma2 { p.gamma2 } else { by_doping(p.nsub) };
            let near = (surface - vbx).sqrt() - self.root_surface;
            let far = (surface * (surface - p.vbm)).sqrt() - surface;
            p.k2 = (gamma1 - gamma2) * near / (2.0 * far + p.vbm);
            p.k1 = gamma2 - 2.0 * p.k2 * (surface - p.vbm).sqrt();
        }
        let turning = || {
            let turn = 0.5 * p.k1 / p.k2;
            0.9 * (surface - turn * turn)
        };
        self.lowest_body = if card.release == Bsim3::V3_0 {
            if p.k2 > 0.0 { turning().clamp(-30.0, -3.0) } else { -10.0 }
        } else if p.k2 < 0.0 {
            turning().clamp(-30.0, -3.0).min(p.vbm)
        } else {
            p.vbm.min(-30.0)
        };
        let ratio = card.oxide / card.reference_oxide;
        (self.k1, self.k2) = (p.k1 * ratio, p.k2 * ratio);
    }

    /// The threshold, and the flat-band voltages that belong to it.
    fn set_threshold(&mut self, card: &Card) {
        let p = &self.p;
        // Volts across the depletion layer and the oxide at threshold.
        let across = self.surface + p.k1 * self.root_surface;
        (self.flat_band, self.threshold) = match (card.given.vfb, card.given.vth0) {
            (true, true) => (p.vfb, card.polarity * p.vth0),
            (false, true) => (card.polarity * p.vth0 - across, card.polarity * p.vth0),
            // `vfb` is its default if the card does not give it.
            (given, false) => {
                let flat_band = if given { p.vfb } else { -1.0 };
                (flat_band, flat_band + across)
            }
        };
        let reach = self.characteristic * self.depletion.sqrt();
        let at_middle = |factor: f64| lowering(-0.5 * factor * self.length / reach);
        self.barrier_lowering = at_middle(p.dsub);
        self.output_lowering = p.pdibl1 * at_middle(p.drout) + p.pdibl2;
        let narrow = p.dvt0w
            * bounded_lowering(-0.5 * p.dvt1w * self.width * self.length / reach)
            * self.barrier;
        let short = p.dvt0 * bounded_lowering(-0.5 * p.dvt1 * self.length / reach) * self.barrier;
        let at_rest =
            self.threshold - narrow - short + p.k3 * self.narrow_width() + self.fixed_shift();
        self.flat_band_at_rest = at_rest - across;
    }

    /// Applies `delvto`. It counts as a change of the flat-band voltage.
    fn shift_threshold(&mut self, volts: f64) {
        self.threshold += volts;
        self.flat_band += volts;
        self.flat_band_at_rest += volts;
    }

    /// The gate voltage without what the depletion of the gate takes.
    pub(super) fn effective_gate<const N: usize>(&self, release: Bsim3, gate: Dual<N>) -> Dual<N> {
        let polysilicon = Polysilicon {
            onset: self.flat_band + self.surface,
            doping: self.p.ngate,
            charge: CHARGE * SILICON,
            capacitance: self.oxide_capacitance,
        };
        if release == Bsim3::V3_0 {
            polysilicon.effective_with_sharp_limit(gate)
        } else {
            polysilicon.effective(gate)
        }
    }

    /// Shift of the threshold of a narrow channel per unit of `k3`, in volts.
    pub(super) fn narrow_width(&self) -> f64 {
        self.oxide * self.surface / (self.width + self.p.w0)
    }

    /// Shift of the threshold by non-uniform doping and temperature.
    pub(super) fn fixed_shift(&self) -> f64 {
        let p = &self.p;
        let doping = (1.0 + p.nlx / self.length).sqrt() - 1.0;
        self.k1 * doping * self.root_surface + (p.kt1 + p.kt1l / self.length) * self.rise
    }
}
