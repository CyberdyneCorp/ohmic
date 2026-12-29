//! The parameters in which the levels differ.

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

use ohmic_base::SimResult;
use ohmic_device::ModelCard;

use super::card::SILICON;
use super::depletion::DepletionLaw;
use super::empirical::EmpiricalLaw;
use super::law::Channel;
use super::power::{PowerCard, PowerLaw};
use super::square::SquareLaw;
use crate::channel_noise::ChannelNoise;
use crate::params::Reader;
use crate::physics::{CHARGE, VACUUM_PERMITTIVITY, band_gap, thermal_voltage};

/// The levels whose models are in another crate, for messages.
const OTHER_LEVELS: &str = "4 for BSIM1, 5 for BSIM2, 8 or 49 for BSIM3, 14 or 54 for BSIM4, 10, \
    55, 56, 57 or 58 for BSIMSOI, 68 for HiSIM2, or 73 for HiSIM_HV";

/// Models that ngspice has at a level and this program does not.
fn left_out(level: f64) -> Option<&'static str> {
    if level == 60.0 {
        Some("this is SOI3 of the University of Southampton, which is left out for its licence")
    } else if level == 61.0 {
        Some("HiSIM2 has level 68 here, as in ngspice")
    } else if level == 62.0 {
        Some("HiSIM_HV has level 73 here, as in ngspice")
    } else {
        None
    }
}

/// Intrinsic carrier density of silicon at room temperature, per cubic metre.
pub(super) const INTRINSIC: f64 = 1.45e16;
/// How far the threshold falls by `eta`, in F m: the published constant.
const FEEDBACK: f64 = 8.15e-22;

/// The equations that `level` selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Physics {
    Square,
    Depletion,
    /// Level 3, and level 9, whose results in ngspice are those of level 3.
    Empirical,
    Power,
}

impl Physics {
    /// Reads `level`, and fails for any that has no model.
    pub(super) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        let level = reader.or(&["level"], 1.0)?;
        if level == 1.0 {
            Ok(Self::Square)
        } else if level == 2.0 {
            Ok(Self::Depletion)
        } else if level == 3.0 || level == 9.0 {
            Ok(Self::Empirical)
        } else if level == 6.0 {
            Ok(Self::Power)
        } else {
            let message = left_out(level)
                .map_or_else(|| format!("use 1, 2, 3, 6, 9, {OTHER_LEVELS}"), str::to_owned);
            Err(reader.error(format!("`level` = {level} is not supported; {message}")))
        }
    }

    /// Whether the card may be without an oxide, as at levels 1 and 6.
    fn is_plain(self) -> bool {
        matches!(self, Self::Square | Self::Power)
    }

    /// Default of `tox`.
    pub(super) fn oxide_thickness(self) -> f64 {
        if self.is_plain() { 0.0 } else { 1e-7 }
    }

    /// Intrinsic carrier density at the temperature of the parameters. Only
    /// level 3 lets it follow the temperature, as in ngspice.
    pub(super) fn intrinsic(self, kelvin: f64) -> f64 {
        /// Temperature in kelvin at which [`INTRINSIC`] holds.
        const ROOM: f64 = 300.0;
        if self != Self::Empirical {
            return INTRINSIC;
        }
        let energy = 0.5 * band_gap(kelvin) / thermal_voltage(1.0);
        INTRINSIC * (kelvin / ROOM).powf(1.5) * (energy * (1.0 / ROOM - 1.0 / kelvin)).exp()
    }

    /// Default of `mjsw`.
    pub(super) fn side_grading(self) -> f64 {
        if self.is_plain() { 0.5 } else { 0.33 }
    }

    /// Reads the factor of the current: `kp`, or `kc` of level 6, which is half
    /// as large for the same mobility. `ideal` is the mobility times the oxide.
    pub(super) fn transconductance(
        self,
        reader: &mut Reader<'_>,
        ideal: Option<f64>,
    ) -> SimResult<f64> {
        if self == Self::Power {
            reader.magnitude(&["kc"], ideal.map_or(5e-5, |ideal| 0.5 * ideal))
        } else {
            reader.magnitude(&["kp"], ideal.unwrap_or(2e-5))
        }
    }

    /// The values of `nlev`, the default first. The thermal noise of `nlev=3`
    /// is that of a square law.
    pub(super) fn noise_laws(self) -> &'static [i32] {
        if self == Self::Power { &[2, 0, 1] } else { &[2, 0, 1, 3] }
    }

    /// The thermal noise of the channel for one value of `nlev`.
    pub(super) fn channel_noise(self, r: &mut Reader<'_>, law: i32) -> SimResult<ChannelNoise> {
        let coefficient = if self == Self::Power { 1.0 } else { r.or(&["gdsnoi"], 1.0)? };
        Ok(ChannelNoise { by_region: law == 3, coefficient })
    }

    /// The error for a parameter that a card without `level` does not have.
    pub(super) fn missing_level(name: &str) -> String {
        format!(
            "unknown parameter `{name}`; a card without `level` is level 1, use 2, 3, 6, 9, {OTHER_LEVELS}"
        )
    }
}

/// Why a parameter that SPICE knows for another level has no effect on this card.
pub(crate) fn why_ignored(card: &ModelCard, name: &str) -> Option<&'static str> {
    if !matches!(card.kind.as_str(), "nmos" | "pmos") {
        return None;
    }
    let level = card.params.number("level")?;
    let is_empirical = level == 3.0 || level == 9.0;
    if level == 2.0 && ONLY_EMPIRICAL.contains(&name) {
        Some("only level 3 uses it")
    } else if is_empirical && name == "lambda" {
        Some("only levels 1, 2 and 6 use it; `kappa` is the parameter of level 3")
    } else if is_empirical && ONLY_DEPLETION.contains(&name) {
        Some("only level 2 uses it")
    } else if (level == 2.0 || is_empirical) && name == TRANSVERSE {
        Some("SPICE3, ngspice and PSpice do not use it")
    } else if level == 6.0 && UNUSED_POWER.contains(&name) {
        Some("level 6 of ngspice does not use it")
    } else {
        None
    }
}

const ONLY_EMPIRICAL: [&str; 3] = ["eta", "theta", "kappa"];
const ONLY_DEPLETION: [&str; 3] = ["ucrit", "uexp", "neff"];
const TRANSVERSE: &str = "utra";
const UNUSED_POWER: [&str; 3] = ["nvth", "ps", "xj"];

/// Parameters of levels 2 and 3 alone.
#[derive(Clone, Copy, Debug)]
pub(super) struct ShortChannel {
    /// `delta`, for the threshold of narrow channels.
    narrow: f64,
    junction_depth: f64,
    /// Drift velocity in m/s, if it limits the current.
    velocity: Option<f64>,
    /// Fast surface states per m².
    surface_states: f64,
}

impl ShortChannel {
    fn read(r: &mut Reader<'_>) -> SimResult<Self> {
        let velocity = r.magnitude(&["vmax"], 0.0)?;
        Ok(Self {
            narrow: r.or(&["delta"], 0.0)?,
            junction_depth: r.magnitude(&["xj"], 0.0)?,
            velocity: (velocity > 0.0).then_some(velocity),
            surface_states: r.magnitude(&["nfs"], 0.0)? * 1e4,
        })
    }

    /// Bulk charge added at the edges of a channel of this width, relative to
    /// the oxide. `edge` is the share of a circle around each edge.
    fn at_width(&self, oxide: f64, width: f64, edge: f64) -> f64 {
        self.narrow * edge * SILICON * VACUUM_PERMITTIVITY / (oxide * width)
    }

    fn relative_states(&self, oxide: f64) -> f64 {
        CHARGE * self.surface_states / oxide
    }
}

/// The parameters of the channel that belong to one level.
#[derive(Clone, Copy, Debug)]
pub(super) enum Level {
    Square {
        modulation: f64,
    },
    Depletion {
        short: ShortChannel,
        modulation: Option<f64>,
        mobility_drive: f64,
        mobility_exponent: f64,
        charge_factor: f64,
    },
    Empirical {
        short: ShortChannel,
        feedback: f64,
        degradation: f64,
        field_factor: f64,
    },
    Power(PowerCard),
}

/// What every level needs to know about a transistor at its temperature.
#[derive(Clone, Copy, Debug)]
pub(super) struct Common {
    pub(super) built_in: f64,
    pub(super) body_effect: f64,
    pub(super) surface_potential: f64,
    pub(super) thermal: f64,
    pub(super) gain: f64,
    pub(super) width: f64,
    pub(super) length: f64,
    pub(super) lateral: f64,
    /// Mobility at the temperature of the parameters, and what the present
    /// temperature divides it by.
    pub(super) mobility: f64,
    pub(super) warmth: f64,
    /// Oxide capacitance per area.
    pub(super) oxide: f64,
    /// Width of the depletion layer at one volt; zero without `nsub`.
    pub(super) depletion: f64,
    pub(super) junction_potential: f64,
}

impl Level {
    pub(super) fn read(
        r: &mut Reader<'_>,
        physics: Physics,
        oxide: Option<f64>,
    ) -> SimResult<Self> {
        if physics == Physics::Square {
            return Ok(Self::Square { modulation: r.magnitude(&["lambda"], 0.0)? });
        }
        if physics == Physics::Power {
            return Self::read_power(r);
        }
        let Some(oxide) = oxide else {
            return Err(r.error("`tox` must be greater than zero"));
        };
        let short = ShortChannel::read(r)?;
        r.number(&[TRANSVERSE])?;
        if physics == Physics::Depletion {
            r.ignore(&ONLY_EMPIRICAL)?;
            let modulation = r.magnitude(&["lambda"], 0.0)?;
            // The critical field is given in V/cm.
            let field = r.magnitude(&["ucrit"], 1e4)? * 100.0;
            return Ok(Self::Depletion {
                short,
                modulation: (modulation > 0.0).then_some(modulation),
                mobility_drive: field * SILICON * VACUUM_PERMITTIVITY / oxide,
                mobility_exponent: r.magnitude(&["uexp"], 0.0)?,
                charge_factor: r.positive(&["neff"], 1.0)?,
            });
        }
        r.ignore(&ONLY_DEPLETION)?;
        r.ignore(&["lambda"])?;
        Ok(Self::Empirical {
            short,
            feedback: r.or(&["eta"], 0.0)?,
            degradation: r.magnitude(&["theta"], 0.0)?,
            field_factor: r.magnitude(&["kappa"], 0.2)?,
        })
    }

    fn read_power(r: &mut Reader<'_>) -> SimResult<Self> {
        r.ignore(&UNUSED_POWER)?;
        let modulation = r.magnitude(&["lambda"], 0.0)?;
        Ok(Self::Power(PowerCard {
            voltage: [r.positive(&["kv"], 2.0)?, r.magnitude(&["nv"], 0.5)?],
            exponent: r.positive(&["nc"], 1.0)?,
            linear_body: r.or(&["gamma1"], 0.0)?,
            feedback: r.or(&["sigma"], 0.0)?,
            modulation: [r.magnitude(&["lambda0"], modulation)?, r.or(&["lambda1"], 0.0)?],
        }))
    }

    /// `lambda`, where the noise of the channel follows it.
    pub(super) fn modulation(&self) -> f64 {
        match *self {
            Self::Square { modulation } => modulation,
            Self::Depletion { .. } | Self::Empirical { .. } | Self::Power(_) => 0.0,
        }
    }

    /// The equations of the channel of one transistor.
    pub(super) fn channel(&self, common: &Common) -> Channel {
        let &Common { built_in, body_effect, surface_potential, thermal, gain, .. } = common;
        let &Common { width, length, mobility, oxide, depletion, .. } = common;
        let square =
            |modulation| SquareLaw { built_in, body_effect, surface_potential, gain, modulation };
        match *self {
            Self::Square { modulation } => Channel::Square(square(modulation)),
            Self::Power(card) => Channel::Power(PowerLaw { card, square: square(0.0) }),
            Self::Depletion {
                short,
                modulation,
                mobility_drive,
                mobility_exponent,
                charge_factor,
            } => Channel::Depletion(DepletionLaw {
                built_in,
                body_effect,
                surface_potential,
                thermal,
                gain,
                length,
                mobility,
                velocity: short.velocity,
                narrow: short.at_width(oxide, width, FRAC_PI_4),
                junction_depth: short.junction_depth,
                depletion,
                surface_states: short.relative_states(oxide),
                mobility_drive,
                mobility_exponent,
                modulation,
                charge_factor,
                least_length: if depletion > 0.0 {
                    depletion * common.junction_potential.sqrt()
                } else {
                    0.25e-6
                },
            }),
            Self::Empirical { short, feedback, degradation, field_factor } => {
                Channel::Empirical(EmpiricalLaw {
                    built_in,
                    body_effect,
                    surface_potential,
                    thermal,
                    gain,
                    length,
                    mobility: mobility / common.warmth,
                    velocity: short.velocity,
                    feedback: feedback * FEEDBACK / (oxide * length.powi(3)),
                    narrow: short.at_width(oxide, width, FRAC_PI_2),
                    junction_depth: short.junction_depth,
                    lateral: common.lateral,
                    depletion,
                    surface_states: short.relative_states(oxide),
                    degradation,
                    field_factor,
                })
            }
        }
    }
}
