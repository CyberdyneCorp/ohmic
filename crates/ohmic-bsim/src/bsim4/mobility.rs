//! Mobility of the carriers in the vertical field of the gate.
//!
//! Derived from `b4ld.c` and `b4temp.c` of BSIM4 4.8.3, 4.7.0, 4.6.5 and 4.5.0
//! of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::setup::Setup;
use super::threshold::lift;
use crate::version::Bsim4;

/// The law of the mobility, `mobmod`, with its constants.
#[derive(Clone, Debug)]
pub(super) struct Mobility {
    law: Law,
    /// Without a field, in m²/(V s).
    low: f64,
    /// Fall with the field and with its square, and the bulk effect on it, for
    /// voltages above the threshold in volts.
    linear: f64,
    square: f64,
    by_bulk: f64,
    /// Coulomb scattering, for voltages as well.
    coulomb: f64,
    /// Added to the voltage that makes the field.
    offset: f64,
    /// Voltage of the bulk charge that takes the place of the threshold.
    onset: f64,
    /// Exponents of the field and of Coulomb scattering.
    exponents: [f64; 2],
    /// Effective gate voltage at the threshold for `mobmod=3`.
    at_threshold: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Law {
    /// A polynomial of the field: `mobmod` 0 and 4, or 1 and 5 where the bulk
    /// changes the whole. Only the first of each uses the threshold.
    Polynomial {
        whole: bool,
        by_threshold: bool,
    },
    /// A power of the field: `mobmod` 2 and 6.
    Power {
        by_threshold: bool,
    },
    /// `mobmod=3`.
    Universal,
    /// The laws of version 4.5, with another Coulomb term.
    OldPolynomial {
        whole: bool,
    },
    OldPower,
}

impl Mobility {
    pub(super) fn new(setup: &Setup<'_>) -> Self {
        let (card, p) = (setup.card, &setup.p);
        let thickness = card.oxide.thickness;
        let choices = &card.choices;
        let old = card.release == Bsim4::V4_5;
        let law = match (choices.mobility, old) {
            (0, false) => Law::Polynomial { whole: false, by_threshold: true },
            (1, false) => Law::Polynomial { whole: true, by_threshold: true },
            (2, false) => Law::Power { by_threshold: true },
            (3, false) => Law::Universal,
            (4, _) => Law::Polynomial { whole: false, by_threshold: false },
            (5, _) => Law::Polynomial { whole: true, by_threshold: false },
            (6, _) => Law::Power { by_threshold: false },
            (0, true) => Law::OldPolynomial { whole: false },
            (1, true) => Law::OldPolynomial { whole: true },
            _ => Law::OldPower,
        };
        let materials =
            choices.other_materials && !(choices.thickness_given && card.release >= Bsim4::V4_7);
        let semiconductor = &card.oxide.semiconductor;
        let work = semiconductor.phig - semiconductor.easub - 0.5 * setup.gap + 0.45;
        let offset = if materials { -2.0 * card.polarity * work } else { 0.0 };
        let bulk_charge = if card.polarity > 0.0 { 2.0 } else { 2.5 };
        Self {
            law,
            low: setup.mobility,
            linear: p.ua,
            square: p.ub,
            by_bulk: p.uc,
            coulomb: p.ud,
            offset,
            onset: (bulk_charge * setup.body_drop(setup.phi)).max(0.0),
            exponents: [p.eu, p.ucs],
            at_threshold: if law == Law::Universal { at_threshold(setup) } else { 1.0 },
        }
        .for_voltages(thickness)
    }

    /// Turns the coefficients of fields into those of voltages over `thickness`.
    fn for_voltages(self, thickness: f64) -> Self {
        let [power, _] = self.exponents;
        let whole = matches!(
            self.law,
            Law::Polynomial { whole: true, .. } | Law::OldPolynomial { whole: true }
        );
        let scale = match self.law {
            Law::Polynomial { .. } | Law::OldPolynomial { .. } => 1.0 / thickness,
            Law::Power { .. } | Law::OldPower => thickness.powf(-power),
            Law::Universal => (1e-8 / 6.0 / thickness).powf(power),
        };
        let coulomb = match self.law {
            Law::Universal => 1.0,
            // The voltage is divided by the thickness twice.
            Law::OldPower => thickness.powi(4),
            _ => thickness * thickness,
        };
        Self {
            linear: self.linear * scale,
            square: self.square / (thickness * thickness),
            by_bulk: if whole { self.by_bulk } else { self.by_bulk * scale },
            coulomb: self.coulomb * coulomb,
            ..self
        }
    }

    /// The mobility for the effective gate voltage `drive`.
    pub(super) fn at(&self, drive: Dual<3>, threshold: Dual<3>, bulk: Dual<1>) -> Dual<3> {
        let slowing = match self.law {
            Law::Polynomial { whole, by_threshold } => {
                let field = if by_threshold {
                    drive + threshold * 2.0 + self.offset
                } else {
                    drive + (self.onset + self.offset)
                };
                self.polynomial(field, bulk, whole)
                    + self.scattering(drive, threshold, by_threshold)
            }
            Law::Power { by_threshold } => {
                self.power(drive, bulk) + self.scattering(drive, threshold, by_threshold)
            }
            Law::Universal => {
                let screening = (drive * (0.5 / self.at_threshold) + 0.5).powf(-self.exponents[1]);
                self.power(drive, bulk) + screening * self.coulomb
            }
            Law::OldPolynomial { whole } => {
                let field = drive + threshold * 2.0;
                self.polynomial(field, bulk, whole) + (threshold / field).square() * self.coulomb
            }
            Law::OldPower => {
                let scattering = (threshold / (drive + self.onset)).square();
                self.power(drive, bulk) + scattering * self.coulomb
            }
        };
        self.low / above_zero(slowing)
    }

    fn polynomial(&self, field: Dual<3>, bulk: Dual<1>, whole: bool) -> Dual<3> {
        if whole {
            let slowing = field * (field * self.square + self.linear);
            slowing * lift(bulk * self.by_bulk + 1.0)
        } else {
            field * (field * self.square + lift(bulk * self.by_bulk + self.linear))
        }
    }

    fn power(&self, drive: Dual<3>, bulk: Dual<1>) -> Dual<3> {
        (drive + self.onset).powf(self.exponents[0]) * lift(bulk * self.by_bulk + self.linear)
    }

    fn scattering(&self, drive: Dual<3>, threshold: Dual<3>, by_threshold: bool) -> Dual<3> {
        if self.coulomb == 0.0 {
            return Dual::constant(0.0);
        }
        if by_threshold {
            let screening = drive + (threshold.square() + 1e-4).sqrt() * 2.0;
            (threshold / screening).square() * self.coulomb
        } else {
            let screening = drive + 2.0 * (self.onset * self.onset + 1e-4).sqrt();
            (self.onset / screening).square() * self.coulomb
        }
    }
}

/// `1 + x`, continued for `x` below -0.8 so that it stays above zero.
fn above_zero(x: Dual<3>) -> Dual<3> {
    if x.value >= -0.8 { x + 1.0 } else { (x + 0.6) / (x * 10.0 + 7.0) }
}

/// The effective gate voltage where the gate is at the threshold.
fn at_threshold(setup: &Setup<'_>) -> f64 {
    let subthreshold = super::channel::Subthreshold::new(setup);
    let barrier = super::maths::barrier_at(setup.p.dvt1 * setup.size.leff / setup.barrier_length());
    let swing = Dual::<0>::constant(setup.swing_at_rest(barrier));
    subthreshold.drive(Dual::constant(0.0), swing).value
}
