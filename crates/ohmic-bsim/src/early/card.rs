//! Model cards of BSIM1 and BSIM2.
//!
//! Defaults, units and limits are those of `b1set.c`, `b1temp.c`, `b2set.c` and
//! `b2temp.c` of the University of California, Berkeley, and changed; see
//! `NOTICE.md`.

use ohmic_base::SimResult;
use ohmic_device::ModelCard;
use ohmic_models::kit::{Depletion, Dual, Reader, device_error};

use super::{bsim1, bsim2};
use crate::common::{Charges, InverseSize, Notes};
use crate::version::Early;

/// Permittivity of silicon dioxide in F/cm.
const OXIDE: f64 = 3.453e-13;

/// Least saturation current of a junction in amperes.
const LEAST_SATURATION: f64 = 1e-15;

/// Metres in a micrometre.
const MICROMETRE: f64 = 1e-6;

/// Makes two types of a list of parameters, whose fields have the names that a
/// card uses: `Scales` with their dependences on length and width, which have
/// an `l` or a `w` before the name, and `Sized` with the values for one size.
macro_rules! scaled_table {
    ($( $name:ident = $default:expr; )*) => {
        /// The parameters with their dependences on the size.
        #[derive(Clone, Debug)]
        pub(super) struct Scales { $( $name: $crate::common::Scaled, )* }

        /// Their values for one size.
        #[derive(Clone, Copy, Debug)]
        pub(super) struct Sized { $( $name: f64, )* }

        impl Scales {
            /// Reads all of them.
            pub(super) fn read(
                reader: &mut ohmic_models::kit::Reader<'_>,
            ) -> ohmic_base::SimResult<Self> {
                Ok(Self { $(
                    $name: $crate::common::Scaled::read_by_sides(
                        reader,
                        [
                            stringify!($name),
                            concat!("l", stringify!($name)),
                            concat!("w", stringify!($name)),
                        ],
                        $default,
                    )?,
                )* })
            }

            fn sized(&self, size: $crate::common::InverseSize) -> Sized {
                Sized { $( $name: self.$name.at(size), )* }
            }
        }
    };
}
pub(super) use scaled_table;

/// The parameters of the channel.
#[derive(Clone, Debug)]
enum Channel {
    One(Box<bsim1::Card>),
    Two(Box<bsim2::Card>),
}

/// One side of a junction: capacitance, potential in volts and grading.
#[derive(Clone, Copy, Debug)]
struct Side {
    capacitance: f64,
    potential: f64,
    grading: f64,
}

/// The parameters of a card.
#[derive(Clone, Debug)]
pub(super) struct Card {
    pub(super) model: Early,
    /// 1 for `nmos`, -1 for `pmos`.
    pub(super) polarity: f64,
    channel: Channel,
    /// By how much length and width are less than drawn, in metres: `dl`, `dw`.
    shrink: [f64; 2],
    /// Thickness of the oxide in micrometres.
    oxide: f64,
    /// Overlap of the gate over source, drain and bulk in F/m.
    overlaps: [f64; 3],
    /// Resistance of drain and source in ohms per square.
    sheet_resistance: f64,
    /// Saturation current of the junctions in A/m^2.
    saturation: f64,
    bottom: Side,
    edge: Side,
    /// Coefficient and exponent of the flicker noise.
    pub(super) flicker: [f64; 2],
}

/// The channel of one size.
#[derive(Clone, Copy, Debug)]
pub(super) enum Equations {
    One(bsim1::Channel),
    Two(bsim2::Channel),
}

/// Current of the channel, its threshold and the voltage where it saturates.
pub(super) struct Conduction {
    pub(super) current: Dual<3>,
    pub(super) threshold: Dual<3>,
    pub(super) saturation: Dual<3>,
}

/// A transistor of one size.
#[derive(Clone, Copy, Debug)]
pub(super) struct Size {
    pub(super) equations: Equations,
    /// Overlap of the gate over source, drain and bulk in farads.
    pub(super) overlaps: [f64; 3],
    /// Divides the flicker noise: area times the square of the oxide capacitance
    /// in F/cm^2.
    pub(super) flicker_area: f64,
    /// Threshold without voltage at the bulk.
    pub(super) threshold: f64,
}

/// A junction from the bulk to drain or source.
#[derive(Clone, Copy, Debug)]
pub(super) struct Junction {
    pub(super) saturation: f64,
    pub(super) layers: [Depletion; 2],
}

/// The larger of `value` and a constant.
pub(super) fn at_least(value: Dual<3>, least: f64) -> Dual<3> {
    if value.value > least { value } else { Dual::constant(least) }
}

/// The smaller of `value` and a constant.
pub(super) fn at_most(value: Dual<3>, most: f64) -> Dual<3> {
    if value.value < most { value } else { Dual::constant(most) }
}

impl Card {
    /// Reads `card` for `instance`.
    pub(super) fn read(instance: &str, card: &ModelCard, model: Early) -> SimResult<Self> {
        Self::parse(&mut Reader::model(instance, card), &card.kind, model)
    }

    /// Reads the parameters. Those it does not know are left over in `reader`.
    pub(super) fn parse(r: &mut Reader<'_>, kind: &str, model: Early) -> SimResult<Self> {
        if r.number(&["tox"])?.is_none() {
            return Err(r.error("`tox` is missing: this level has no default for it"));
        }
        // `version` may be a word.
        let _ = r.number(&["level", "version"]);
        r.ignore(unused(model))?;
        let mut side = |names: [&'static str; 3]| -> SimResult<Side> {
            Ok(Side {
                capacitance: r.magnitude(&[names[0]], 0.0)?,
                potential: r.or(&[names[1]], 0.0)?,
                grading: r.fraction(&[names[2]], 0.0)?,
            })
        };
        let bottom = side(["cj", "pb", "mj"])?;
        let edge = side(["cjsw", "pbsw", "mjsw"])?;
        Ok(Self {
            model,
            polarity: if kind == "pmos" { -1.0 } else { 1.0 },
            channel: match model {
                Early::Bsim1 => Channel::One(Box::new(bsim1::Card::read(r)?)),
                Early::Bsim2 => Channel::Two(Box::new(bsim2::Card::read(r)?)),
            },
            shrink: [r.or(&["dl"], 0.0)? * MICROMETRE, r.or(&["dw"], 0.0)? * MICROMETRE],
            oxide: r.positive(&["tox"], 1.0)?,
            overlaps: [r.or(&["cgso"], 0.0)?, r.or(&["cgdo"], 0.0)?, r.or(&["cgbo"], 0.0)?],
            sheet_resistance: r.magnitude(&["rsh"], 0.0)?,
            saturation: r.magnitude(&["js"], 0.0)?,
            bottom,
            edge,
            flicker: [r.magnitude(&["kf"], 0.0)?, r.or(&["af"], 1.0)?],
        })
    }

    /// What the user has to know about values of the card.
    pub(super) fn notes(&self, card: &ModelCard) -> Notes {
        let mut notes = Notes::default();
        for name in unused(self.model) {
            if card.params.number(name).is_some() {
                let message = format!("`{name}` has no effect: the model does not use it");
                notes.add(name, message);
            }
        }
        for (name, side) in [("pb", self.bottom), ("pbsw", self.edge)] {
            if side.capacitance > 0.0 {
                notes.at_least(name, side.potential, 0.1);
            }
        }
        if let Channel::Two(channel) = &self.channel
            && channel.hides_the_bulk()
        {
            notes.add(
                "vbb",
                "`vbb` is not negative, so the voltage of the bulk has no effect: it counts as \
                 at least twice `vbb`"
                    .to_owned(),
            );
        }
        notes
    }

    /// The transistor `name` of this drawn length and width in metres.
    pub(super) fn sized(&self, name: &str, length: f64, width: f64) -> SimResult<Size> {
        let effective = [length - self.shrink[0], width - self.shrink[1]];
        for (size, what) in effective.into_iter().zip(["length", "width"]) {
            if size <= 0.0 {
                return Err(device_error(name, format!("the effective {what} is {size:e} m")));
            }
        }
        let [long, wide] = effective;
        // In F/cm^2.
        let oxide = OXIDE / (self.oxide * 1e-4);
        let inverse = InverseSize::new(long, wide, true);
        let gain = oxide * wide / long;
        // In square centimetres.
        let charge = oxide * long * wide * 1e4;
        let equations = match &self.channel {
            Channel::One(card) => Equations::One(card.sized(inverse, long, gain, charge)),
            Channel::Two(card) => Equations::Two(card.sized(name, inverse, gain, charge)?),
        };
        let [source, drain, bulk] = self.overlaps;
        Ok(Size {
            equations,
            overlaps: [source * width, drain * width, bulk * long],
            flicker_area: long * wide * oxide * oxide,
            threshold: equations.conduct([0.0; 3]).threshold.value,
        })
    }

    /// The junction of a diffusion with this area and perimeter.
    pub(super) fn junction(&self, area: f64, perimeter: f64) -> Junction {
        let layer = |side: &Side, size: f64| {
            Depletion::new(side.capacitance * size, side.potential.max(0.1), side.grading, 0.0)
        };
        Junction {
            saturation: (area * self.saturation).max(LEAST_SATURATION),
            layers: [layer(&self.bottom, area), layer(&self.edge, perimeter)],
        }
    }

    /// The conductance of a diffusion with this many squares, or zero for none.
    pub(super) fn conductance(&self, squares: f64) -> f64 {
        let ohms = self.sheet_resistance * squares;
        if ohms > 0.0 { 1.0 / ohms } else { 0.0 }
    }
}

/// Parameters that ngspice accepts without using them.
fn unused(model: Early) -> &'static [&'static str] {
    match model {
        Early::Bsim1 => &["temp", "wdf", "dell"],
        Early::Bsim2 => &["wdf", "dell", "xpart"],
    }
}

impl Equations {
    /// The channel at `vgs`, `vds` and `vbs`, with `vds >= 0`.
    pub(super) fn conduct(&self, at: [f64; 3]) -> Conduction {
        match self {
            Self::One(channel) => channel.conduct(at),
            Self::Two(channel) => channel.conduct(at),
        }
    }

    /// Its charges.
    pub(super) fn charges(&self, at: [f64; 3]) -> Charges {
        match self {
            Self::One(channel) => channel.charges(at),
            Self::Two(channel) => channel.charges(at),
        }
    }
}
