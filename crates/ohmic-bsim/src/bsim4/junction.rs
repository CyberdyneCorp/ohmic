//! The junctions between bulk and source or drain.
//!
//! Derived from `b4ld.c` and `b4temp.c` of BSIM4 4.8.3, 4.7.0, 4.6.5 and 4.5.0
//! of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.
//!
//! The exponentials without a limit of `diomod=0` are continued as straight
//! lines above an exponent of 100, so that they stay finite.

use ohmic_models::kit::{Depletion, Dual};

use super::card::JunctionCard;
use super::geometry::Diffusion;
use super::maths::exp_wide;
use super::setup::Setup;
use crate::common::{LARGEST_EXPONENT, Notes, SMALLEST, exp_continued};
use crate::version::Bsim4;

/// Current without an area in version 4.5, in amperes.
const OLD_LEAKAGE: f64 = 1e-14;

/// One junction with its three parts: bottom, sidewall and edge at the gate.
#[derive(Clone, Copy, Debug)]
pub(super) struct Junction {
    diode: Diode,
    traps: [Option<Traps>; 3],
    charges: [Depletion; 3],
    /// Parts whose extent is below zero, which versions 4.5 and 4.6 allow.
    negative: [bool; 3],
}

/// The current by diffusion and breakdown.
#[derive(Clone, Copy, Debug)]
enum Diode {
    /// No area, or no current.
    None,
    /// `diomod=0`: no series resistance, and a breakdown.
    Free { saturation: f64, scale: f64, breakdown: Breakdown },
    /// `diomod=1`: straight above a current, and no breakdown.
    Forward { saturation: f64, scale: f64, forward: Line },
    /// `diomod=2`: straight above a current in both directions.
    Both { saturation: f64, scale: f64, breakdown: Breakdown, forward: Line, reverse: Line },
}

/// Breakdown at a voltage, with a factor on the current there.
#[derive(Clone, Copy, Debug)]
struct Breakdown {
    factor: f64,
    voltage: f64,
    /// Its current without bias, by the saturation current.
    at_rest: f64,
}

/// A straight line from `voltage` on.
#[derive(Clone, Copy, Debug)]
struct Line {
    voltage: f64,
    current: f64,
    slope: f64,
}

impl Line {
    fn at(&self, volts: Dual<1>) -> Dual<1> {
        (volts - self.voltage) * self.slope + self.current
    }
}

/// Tunnelling helped by traps in one part of the junction.
#[derive(Clone, Copy, Debug)]
struct Traps {
    current: f64,
    /// Slope of the exponent in volts, and the voltage of the field.
    scale: f64,
    field: f64,
}

impl Traps {
    fn at(&self, volts: Dual<1>) -> Dual<1> {
        let left = self.field - volts;
        let exponent = if left.value < self.field * 1e-3 {
            volts * (-1e3 / self.scale)
        } else {
            volts * (-self.field / self.scale) / left
        };
        (1.0 - exp_continued(exponent)) * self.current
    }
}

impl Junction {
    /// The junction of `diffusion` by the parameters of its side.
    pub(super) fn new(
        setup: &Setup<'_>,
        card: &JunctionCard,
        diffusion: &Diffusion,
        notes: &mut Notes,
    ) -> Self {
        let edge = setup.size.weff_cj * setup.size.fingers;
        let extent = [diffusion.area, diffusion.perimeter, edge];
        Self {
            diode: Diode::new(setup, card, extent),
            traps: Self::traps(setup, card, extent),
            negative: extent.map(|extent| extent < 0.0),
            charges: std::array::from_fn(|part| {
                let [by_heat, fall] = setup.card.junction_heating[part];
                let rise = setup.heating.rise();
                let (capacitance, name) = (card.capacitance[part], card.names.capacitance[part]);
                let growth = 1.0 + by_heat * rise;
                if growth < 0.0 && capacitance != 0.0 {
                    let message = format!("`{name}` is set to 0 at this temperature");
                    notes.add(name, message);
                }
                let farads = capacitance * growth.max(0.0);
                let potential = card.potential[part] - fall * rise;
                let potential = notes.at_least(card.names.potential[part], potential, 0.01);
                Depletion::new(farads * extent[part], potential, card.grading[part], 0.0)
            }),
        }
    }

    fn traps(
        setup: &Setup<'_>,
        card: &JunctionCard,
        [area, perimeter, edge]: [f64; 3],
    ) -> [Option<Traps>; 3] {
        let warmer = setup.heating.ratio() - 1.0;
        let narrow = if setup.card.release == Bsim4::V4_5 {
            1.0
        } else {
            (setup.card.tunnelling_width / setup.size.weff_cj).sqrt() + 1.0
        };
        let extent = [area, perimeter, edge * narrow];
        std::array::from_fn(|part| {
            let growth = card.tunnelling_growth[part] * setup.gap / setup.thermal * warmer;
            let growth = exp_continued(Dual::<0>::constant(growth)).value;
            let current = growth * extent[part] * card.tunnelling[part];
            let emission = card.tunnelling_emission[part]
                * (1.0 + card.tunnelling_emission_heating[part] * warmer);
            (current != 0.0).then(|| Traps {
                current,
                scale: setup.nominal_thermal * emission,
                field: card.tunnelling_voltage[part],
            })
        })
    }

    /// The current into the bulk side, and the charge on it.
    pub(super) fn current(&self, volts: f64, gmin: f64) -> Dual<1> {
        let [volts] = Dual::variables([volts]);
        let mut current = self.diode.at(volts) + volts * gmin;
        for traps in self.traps.iter().flatten() {
            current = current + traps.at(volts);
        }
        current
    }

    /// The charge on the bulk side.
    pub(super) fn charge(&self, volts: f64) -> Dual<1> {
        let [volts] = Dual::variables([volts]);
        let parts = self.charges.iter().zip(self.negative);
        // As in ngspice, a negative extent only counts in the forward direction.
        parts
            .filter(|(_, negative)| !(*negative && volts.value < 0.0))
            .fold(Dual::constant(0.0), |sum, (part, _)| sum + part.charge(volts))
    }
}

impl Diode {
    fn new(setup: &Setup<'_>, card: &JunctionCard, [area, perimeter, edge]: [f64; 3]) -> Self {
        let materials = &setup.card.oxide.semiconductor;
        let heating = setup.heating;
        let growth = setup.gap / setup.nominal_thermal
            - materials.gap(heating.actual) / setup.thermal
            + card.growth * heating.ratio().ln();
        let growth =
            if heating.actual == heating.nominal { 1.0 } else { (growth / card.emission).exp() };
        let old = setup.card.release == Bsim4::V4_5;
        let [bottom, sidewall, gate] = card.saturation.map(|density| density * growth);
        let saturation = if area > 0.0 || perimeter > 0.0 {
            area * bottom + perimeter * sidewall + edge * gate
        } else if old {
            OLD_LEAKAGE
        } else {
            0.0
        };
        if saturation <= 0.0 {
            return Self::None;
        }
        let scale = setup.thermal * card.emission;
        let law = setup.card.choices.diode;
        let breakdown = Breakdown::new(card, scale);
        match law {
            0 => Self::Free { saturation, scale, breakdown },
            1 => {
                let voltage = knee(scale, card.forward_limit / saturation, 0.0);
                let exp = saturation * (voltage / scale).exp();
                let line = Line { voltage, current: exp - saturation, slope: exp / scale };
                Self::Forward { saturation, scale, forward: line }
            }
            _ => {
                let limits = [card.forward_limit, card.reverse_limit];
                let [forward, reverse] = breakdown.lines(saturation, scale, limits);
                Self::Both { saturation, scale, breakdown, forward, reverse }
            }
        }
    }

    fn at(&self, volts: Dual<1>) -> Dual<1> {
        match self {
            Self::None => Dual::constant(0.0),
            Self::Free { saturation, scale, breakdown } => {
                let reverse = exp_wide((volts + breakdown.voltage) / -scale) * breakdown.factor;
                let forward = exp_wide(volts / *scale);
                (forward - reverse + (breakdown.at_rest - 1.0)) * *saturation
            }
            Self::Forward { saturation, scale, forward } => {
                if volts.value > forward.voltage {
                    return forward.at(volts);
                }
                (exp_floored(volts / *scale) - 1.0) * *saturation
            }
            Self::Both { saturation, scale, breakdown, forward, reverse } => {
                if volts.value > forward.voltage {
                    return forward.at(volts);
                }
                let exp = exp_floored(volts / *scale);
                if volts.value < reverse.voltage {
                    return (exp - 1.0) * reverse.at(volts);
                }
                let broken = exp_floored((volts + breakdown.voltage) / -scale) * breakdown.factor;
                (exp - broken + (breakdown.at_rest - 1.0)) * *saturation
            }
        }
    }
}

impl Breakdown {
    fn new(card: &JunctionCard, scale: f64) -> Self {
        let (factor, voltage) = (card.breakdown_factor, card.breakdown);
        let at_rest =
            if voltage / scale > LARGEST_EXPONENT { SMALLEST } else { (-voltage / scale).exp() };
        Self { factor, voltage, at_rest: factor * at_rest }
    }

    /// Where the currents `limits` are reached in both directions, and the
    /// straight lines from there on.
    fn lines(&self, saturation: f64, scale: f64, limits: [f64; 2]) -> [Line; 2] {
        let voltage = knee(scale, limits[0] / saturation, self.at_rest);
        let exp = (voltage / scale).exp();
        let back = self.at_rest / exp;
        let forward = Line {
            voltage,
            current: saturation * (exp - back + self.at_rest - 1.0),
            slope: saturation * (exp + back) / scale,
        };
        let ratio = limits[1] / saturation;
        let ratio = if ratio > 1.0 { ratio } else { 10.0 };
        let reverse = if self.factor > 0.0 {
            Line {
                voltage: -self.voltage - scale * ((ratio - 1.0) / self.factor).ln(),
                current: saturation * ratio,
                slope: -saturation * (ratio - 1.0) / scale,
            }
        } else {
            Line { voltage: f64::NEG_INFINITY, current: 0.0, slope: 0.0 }
        };
        [forward, reverse]
    }
}

/// `exp(x)`, constant below -34. Straight lines take over long before it
/// overflows, but in the cold that may be far above 34.
fn exp_floored(x: Dual<1>) -> Dual<1> {
    if x.value < -LARGEST_EXPONENT { Dual::constant(SMALLEST) } else { exp_wide(x) }
}

/// The voltage at which the current is `ratio` times the saturation current,
/// with the breakdown current `at_rest`.
fn knee(scale: f64, ratio: f64, at_rest: f64) -> f64 {
    let sum = 1.0 + ratio - at_rest;
    scale * (0.5 * (sum + (sum * sum + 4.0 * at_rest).sqrt())).ln()
}
