//! Charges of a channel whose voltages are known.
//!
//! Derived from `b3ld.c` of BSIM3 3.3.0 and `b4ld.c` of BSIM4 4.8.3 of the UC
//! Berkeley BSIM Research Group, and changed; see `NOTICE.md`.
//!
//! Voltages are seen from the end that acts as the source.

use ohmic_models::kit::Dual;

/// Smoothness of the change to saturation and of the overlaps, in volts.
pub(crate) const SMOOTHNESS: f64 = 0.02;

/// Keeps a division by the gate drive finite, in volts.
const LEAST: f64 = 1e-20;

/// How the charge of the channel divides between source and drain: `xpart`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Partition {
    /// Below 0.5: 40 % at the drain in saturation.
    Forty,
    /// 0.5.
    Even,
    /// Above 0.5: none at the drain in saturation.
    Source,
}

impl Partition {
    /// `None` below zero, which turns the charges off.
    pub(crate) fn of(xpart: f64) -> Option<Self> {
        if xpart < 0.0 {
            None
        } else if xpart < 0.5 {
            Some(Self::Forty)
        } else if xpart > 0.5 {
            Some(Self::Source)
        } else {
            Some(Self::Even)
        }
    }

    /// Share of the drain in saturation.
    pub(crate) fn drain_share(self) -> f64 {
        match self {
            Self::Forty => 0.4,
            Self::Even => 0.5,
            Self::Source => 0.0,
        }
    }
}

/// Charges on gate, bulk and drain. The source has the rest.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Charges<const N: usize = 3> {
    pub(crate) gate: Dual<N>,
    pub(crate) bulk: Dual<N>,
    pub(crate) drain: Dual<N>,
}

impl<const N: usize> Charges<N> {
    pub(crate) const NONE: Self = Self::below(Dual::constant(0.0), Dual::constant(0.0));

    /// Without a channel: `gate` lies over the bulk, whose charge is `bulk`.
    pub(crate) const fn below(gate: Dual<N>, bulk: Dual<N>) -> Self {
        Self { gate, bulk, drain: Dual::constant(0.0) }
    }

    /// The charge of the channel itself, on drain and source.
    #[inline]
    pub(crate) fn channel(&self) -> Dual<N> {
        -(self.gate + self.bulk)
    }

    /// All charges times `farads`.
    #[inline]
    pub(crate) fn scaled(self, farads: Dual<N>) -> Self {
        Self { gate: self.gate * farads, bulk: self.bulk * farads, drain: self.drain * farads }
    }

    /// With the charge `surface` between gate and bulk.
    #[inline]
    pub(crate) fn with_surface(self, surface: Dual<N>) -> Self {
        Self { gate: self.gate + surface, bulk: self.bulk - surface, ..self }
    }
}

/// Charge on the gate per farad of the oxide, without a channel, at the voltage
/// `above` the flat band: all of it in accumulation, and in series with the
/// depletion layer above.
#[inline]
pub(crate) fn depletion<const N: usize>(body_effect: f64, above: Dual<N>) -> Dual<N> {
    if above.value <= 0.0 {
        return above;
    }
    if body_effect == 0.0 {
        return Dual::constant(0.0);
    }
    let half = 0.5 * body_effect;
    ((above + half * half).sqrt() - half) * body_effect
}

/// The bias of `capmod=0`, which divides it into regions. In volts.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Regions {
    /// Gate voltage above the flat band, and above the threshold.
    pub(crate) above_flat_band: Dual<3>,
    pub(crate) drive: Dual<3>,
    /// Voltage over the oxide in inversion.
    pub(crate) on_oxide: Dual<3>,
    /// Drain voltage.
    pub(crate) drain: Dual<3>,
}

impl Regions {
    /// The charges per farad of the oxide: accumulation, depletion, and
    /// inversion below and above the edge of saturation.
    pub(crate) fn charges(
        &self,
        partition: Partition,
        body_effect: f64,
        bulk_charge: Dual<3>,
    ) -> Charges {
        let Self { above_flat_band, drive, on_oxide, drain } = *self;
        if above_flat_band.value <= 0.0 || drive.value <= 0.0 {
            let gate = depletion(body_effect, above_flat_band);
            return Charges::below(gate, -gate);
        }
        let saturation = drive / bulk_charge;
        if drain.value >= saturation.value {
            let gate = on_oxide - saturation / 3.0;
            let channel = drive * (-2.0 / 3.0);
            let drain = channel * partition.drain_share();
            return Charges { gate, bulk: -(gate + channel), drain };
        }
        let left = saturation * 2.0 - drain;
        let share = drain / (left * 3.0);
        let bend = share * drain;
        let gate = on_oxide - (drain - bend) * 0.5;
        let scale = bulk_charge * 0.25;
        let channel = scale * (left + bend) * -2.0;
        let on_drain = match partition {
            Partition::Even => channel * 0.5,
            Partition::Source => scale * (drain * 2.0 - left - bend * 3.0),
            Partition::Forty => {
                let sum = (saturation * 8.0 - drain * 6.0) * saturation + drain.square() * 1.2;
                scale * (drain - left - share / left * sum)
            }
        };
        Charges { gate, bulk: -(gate + channel), drain: on_drain }
    }
}

/// The charges of a channel per farad of its oxide, with the voltage `across`
/// it, up to the edge of saturation.
#[inline]
pub(crate) fn inversion<const N: usize>(
    partition: Partition,
    drive: Dual<N>,
    bulk_charge: Dual<N>,
    across: Dual<N>,
) -> Charges<N> {
    let fall = bulk_charge * across;
    let slope = (drive - fall * 0.5 + LEAST) * 12.0;
    let share = fall / slope;
    // Minus the charge of the channel.
    let channel = drive - fall * (0.5 - share);
    let bulk = (1.0 - bulk_charge) * across * (0.5 - share);
    let source = match partition {
        Partition::Even => channel * 0.5,
        Partition::Source => drive * 0.5 + fall * (0.25 - share * 0.5),
        Partition::Forty => {
            let square = fall.square();
            let sum = drive * (square * (2.0 / 3.0) + drive * (drive - fall * (4.0 / 3.0)))
                - square * fall * (2.0 / 15.0);
            sum / slope.square() * 72.0
        }
    };
    Charges { gate: channel - bulk, bulk, drain: source - channel }
}

/// The gate over the lightly doped part of source or drain.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LightlyDoped {
    /// Capacitance in farads.
    pub(crate) farads: f64,
    /// How fast it falls with a voltage below zero, in volts: `ckappa`.
    pub(crate) scale: f64,
}

impl LightlyDoped {
    /// The charge at `volts` between gate and diffusion, of which `below`, at
    /// most zero, depletes the diffusion.
    pub(crate) fn charge(&self, volts: Dual<1>, below: Dual<1>) -> Dual<1> {
        let depleted = ((1.0 - below * (4.0 / self.scale)).sqrt() - 1.0) * (0.5 * self.scale);
        (volts - below - depleted) * self.farads
    }

    /// The same where the depletion starts smoothly.
    pub(crate) fn smooth_charge(&self, volts: Dual<1>) -> Dual<1> {
        let above = volts + SMOOTHNESS;
        self.charge(volts, (above - (above.square() + 4.0 * SMOOTHNESS).sqrt()) * 0.5)
    }
}
