//! The current of the channel and the substrate current of impact ionisation.
//!
//! Derived from `b3ld.c` of BSIM3 3.0 to 3.3.0 of the UC Berkeley BSIM Research
//! Group, and changed; see `NOTICE.md`. The currents are the same from 3.1 on;
//! `releases.rs` has the bounds of 3.0.
//!
//! Voltages are seen from the end that acts as the source, so `vds >= 0`.
//! Quantities that only the body voltage changes carry one derivative.

use ohmic_models::kit::Dual;

use super::card::Card;
use super::size::Size;
use crate::common::constants::SILICON;
use crate::common::{
    GATE, LARGEST, LARGEST_EXPONENT, SMALLEST, Saturating, exp_clamped, lift, saturate,
    saturated_share,
};
use crate::version::Bsim3;

/// A function of the body voltage.
type ByBody = Dual<1>;
/// A function of the gate, drain and body voltage above the acting source.
pub(super) type ByBias = Dual<3>;

/// `ln(1 + exp(x))` for an `x` that does not overflow.
pub(super) fn softplus<const N: usize>(x: Dual<N>) -> Dual<N> {
    let e = x.value.exp();
    x.chain(e.ln_1p(), e / (1.0 + e))
}

/// `e + 2 e²` with `e = exp(-reach / length)`: how drain and source lower the
/// barrier in the middle of a short channel.
fn lowering(reach: f64, length: ByBody) -> ByBody {
    let e = exp_clamped(-reach / length);
    e * (e * 2.0 + 1.0)
}

/// What follows from the body voltage alone.
#[derive(Clone, Copy, Debug)]
pub(super) struct Body {
    /// The body voltage, kept above a lowest one.
    pub(super) voltage: ByBody,
    /// Surface potential and its root.
    pub(super) surface: ByBody,
    pub(super) root_surface: ByBody,
    /// Threshold without drain voltage, and its fall per volt of that.
    threshold: ByBody,
    barrier_lowering: ByBody,
    /// Emission coefficient of the subthreshold current, minus 1, without
    /// drain voltage and per volt of that.
    emission: ByBody,
    emission_by_drain: ByBody,
    /// Coefficient of the bulk charge before `keta`, its fall per volt of gate
    /// drive, and the factor by `keta`.
    bulk_charge: ByBody,
    bulk_charge_by_gate: ByBody,
    bulk_factor: ByBody,
    release: Bsim3,
}

impl Body {
    fn new(release: Bsim3, size: &Size, body: f64) -> Self {
        let p = &size.p;
        let voltage = Self::bounded(size, body);
        let (surface, root_surface) = Self::surface(size, voltage);
        let depletion = root_surface * (size.depletion / size.root_surface);
        let reach = depletion.sqrt() * size.characteristic;
        let half_length = 0.5 * size.length;
        let short = lowering(half_length * p.dvt1, reach * release.length_factor(voltage * p.dvt2));
        let mut threshold =
            root_surface * size.k1 - voltage * size.k2 - short * (p.dvt0 * size.barrier)
                + voltage * (p.k3b * size.narrow_width() + p.kt2 * size.rise)
                + (size.threshold - p.k1 * size.root_surface
                    + p.k3 * size.narrow_width()
                    + size.fixed_shift());
        if p.dvt0w != 0.0 {
            let narrow = release.length_factor(voltage * p.dvt2w);
            let narrow = lowering(half_length * p.dvt1w * size.width, reach * narrow);
            threshold = threshold - narrow * (p.dvt0w * size.barrier);
        }
        let lowering = release.barrier_lowering(voltage * p.etab + p.eta0);
        let coupling = short / size.oxide_capacitance;
        let (bulk_charge, bulk_charge_by_gate) = Self::bulk_charge(size, root_surface, depletion);
        Self {
            voltage,
            surface,
            root_surface,
            threshold,
            barrier_lowering: lowering * size.barrier_lowering,
            emission: (p.nfactor * SILICON / size.oxide_capacitance) / depletion
                + (voltage * p.cdscb + p.cdsc) * coupling
                + p.cit / size.oxide_capacitance,
            emission_by_drain: coupling * p.cdscd,
            bulk_charge,
            bulk_charge_by_gate,
            bulk_factor: release.factor(voltage * p.keta).recip(),
            release,
        }
    }

    /// The body voltage, kept smoothly above a lowest one.
    fn bounded(size: &Size, body: f64) -> ByBody {
        let lowest = size.lowest_body;
        let [body] = Dual::variables([body]);
        let above = body - lowest - 0.001;
        let voltage = (above + (above * above - 0.004 * lowest).sqrt()) * 0.5 + lowest;
        // Far above the lowest one it is the voltage itself.
        if voltage.value < body.value { body } else { voltage }
    }

    /// Surface potential and its root.
    fn surface(size: &Size, voltage: ByBody) -> (ByBody, ByBody) {
        let surface = size.surface;
        if voltage.value > 0.0 {
            let root = size.root_surface * surface / (voltage * 0.5 + surface);
            (surface * surface / (voltage + surface), root)
        } else {
            let surface = surface - voltage;
            (surface, surface.sqrt())
        }
    }

    /// Coefficient of the bulk charge before `keta`, and its fall per volt of
    /// gate drive.
    fn bulk_charge(size: &Size, root_surface: ByBody, depletion: ByBody) -> (ByBody, ByBody) {
        let p = &size.p;
        let body_effect = 0.5 * size.k1 / root_surface;
        let share = size.length / ((depletion * p.xj).sqrt() * 2.0 + size.length);
        let narrow = p.b0 / (size.width + p.b1);
        let coefficient = body_effect * (share * p.a0 + narrow) + 1.0;
        (coefficient, body_effect * share * share * share * (p.ags * p.a0))
    }

    fn threshold_at(&self, drain: ByBias) -> ByBias {
        lift(self.threshold) - lift(self.barrier_lowering) * drain
    }

    /// Coefficient of the bulk charge with this gate drive.
    fn bulk_charge_at(&self, drive: ByBias) -> ByBias {
        let coefficient = lift(self.bulk_charge) - lift(self.bulk_charge_by_gate) * drive;
        self.release.bulk_charge(coefficient, lift(self.bulk_factor))
    }

    /// The same without gate drive, for the charges.
    pub(super) fn bulk_charge_at_rest(&self) -> ByBody {
        self.release.bulk_charge(self.bulk_charge, self.bulk_factor)
    }
}

/// The currents at one bias, and what charges and noise need of them.
#[derive(Clone, Copy, Debug)]
pub(super) struct Channel {
    pub(super) body: Body,
    /// The body voltage as applied.
    pub(super) body_voltage: f64,
    /// The gate voltage without what falls in the gate itself.
    pub(super) gate: ByBias,
    pub(super) threshold: ByBias,
    /// Emission coefficient of the subthreshold current.
    pub(super) emission: ByBias,
    /// Gate voltage above threshold, continued smoothly below it.
    pub(super) drive: ByBias,
    /// Effective mobility in m^2/Vs and resistance of the ends in ohms.
    pub(super) mobility: ByBias,
    /// Effective width in metres.
    pub(super) width: f64,
    pub(super) series: ByBias,
    /// Coefficient of the bulk charge.
    pub(super) bulk_charge: ByBias,
    /// Drain voltage at saturation, and the part of `vds` across the channel.
    pub(super) saturation: ByBias,
    pub(super) across: ByBias,
    /// Current from drain to source, and from drain to bulk.
    pub(super) current: ByBias,
    pub(super) substrate: ByBias,
}

/// The gate voltage above threshold `above`, continued below it so that the
/// same equations give the subthreshold current. `scale` is `n kT/q`.
fn effective_drive(size: &Size, above: ByBias, scale: ByBias) -> ByBias {
    let twice = scale * 2.0;
    let exponent = above / twice;
    let ratio = size.thermal * size.depletion_capacitance / size.oxide_capacitance;
    let below = (2.0 * size.p.voff - above) / twice;
    if exponent.value > LARGEST_EXPONENT {
        above
    } else if below.value > LARGEST_EXPONENT {
        ((above - size.p.voff) / scale).exp() * ratio
    } else {
        twice * softplus(exponent) / (twice * below.exp() / ratio + 1.0)
    }
}

impl Channel {
    /// Evaluates at `vgs`, `vds >= 0` and `vbs`.
    pub(super) fn new(card: &Card, size: &Size, [vgs, vds, vbs]: [f64; 3]) -> Self {
        let body = Body::new(card.release, size, vbs);
        let [vgs] = Dual::variables([vgs]);
        let gate = size.effective_gate(card.release, vgs).lift::<3>([GATE]);
        let drain = Dual { value: vds, slope: [0.0, 1.0, 0.0] };
        let threshold = body.threshold_at(drain);
        let emission =
            card.release.emission(lift(body.emission) + lift(body.emission_by_drain) * drain);
        let drive = effective_drive(size, gate - threshold, emission * size.thermal);
        let reduction = mobility_reduction(card, size, drive, threshold, &body);
        let mobility = size.mobility / reduction;
        let bulk_charge = body.bulk_charge_at(drive);
        let ends = Ends::new(card.release, size, drive, &body);
        let saturating = Saturating {
            drive,
            thermal_drive: drive + 2.0 * size.thermal,
            critical: reduction * (2.0 * size.velocity * size.length / size.mobility),
            bulk_charge,
            share: share(card.release, size, drive),
            loss: ends.width * ends.series * (size.velocity * size.oxide_capacitance),
        };
        let saturation = saturating.voltage();
        let across = saturate(drain, saturation, size.p.delta);
        let rest = drain - across;
        let output = output(size, &body, &saturating, saturation, rest);
        let gain = mobility * ends.width * (size.oxide_capacitance / size.length);
        let sheet = drive * (1.0 - bulk_charge * across / saturating.thermal_drive * 0.5);
        let conductance = gain * sheet / (across / saturating.critical + 1.0);
        let current = conductance * across / (conductance * ends.series + 1.0);
        let current = current * (rest / output + 1.0);
        let substrate = ionisation(size, rest) * current;
        Self {
            gate,
            threshold,
            emission,
            drive,
            mobility,
            width: ends.width.value,
            series: ends.series,
            bulk_charge,
            saturation,
            across,
            current: current * (rest / heated_output(size, rest) + 1.0),
            substrate,
            body_voltage: vbs,
            body,
        }
    }

    /// Coefficient of the bulk charge without `keta`.
    pub(super) fn plain_bulk_charge(&self) -> f64 {
        self.bulk_charge.value / self.body.bulk_factor.value
    }

    /// Gate drive plus `2 kT/q`.
    pub(super) fn reach(&self, size: &Size) -> f64 {
        self.drive.value + 2.0 * size.thermal
    }
}

/// The share of the velocity that saturates.
fn share(release: Bsim3, size: &Size, drive: ByBias) -> ByBias {
    let by_drive = [size.p.a1, size.p.a2];
    if release == Bsim3::V3_0 {
        Bsim3::sharp_share(by_drive, drive)
    } else {
        saturated_share(by_drive, drive)
    }
}

/// How much the gate and body fields lower the mobility: the low-field
/// mobility divided by the effective one.
fn mobility_reduction(
    card: &Card,
    size: &Size,
    drive: ByBias,
    threshold: ByBias,
    body: &Body,
) -> ByBias {
    let p = &size.p;
    let field = |gate: ByBias| gate * (1.0 / size.oxide);
    let linear = || lift(body.voltage * p.uc + p.ua);
    let loss = match card.mobility_law {
        1 => {
            let field = field(drive + threshold * 2.0);
            field * (linear() + field * p.ub)
        }
        2 => {
            let field = field(drive);
            field * (linear() + field * p.ub)
        }
        _ => {
            let field = field(drive + threshold * 2.0);
            field * (field * p.ub + p.ua) * lift(body.voltage * p.uc + 1.0)
        }
    };
    card.release.mobility_reduction(loss)
}

/// Width of the channel and resistance of its lightly doped ends.
struct Ends {
    width: ByBias,
    series: ByBias,
}

impl Ends {
    fn new(release: Bsim3, size: &Size, drive: ByBias, body: &Body) -> Self {
        let p = &size.p;
        let root = lift(body.root_surface - size.root_surface);
        let width = if p.dwg == 0.0 && p.dwb == 0.0 {
            Dual::constant(size.width)
        } else {
            size.width - (drive * p.dwg + root * p.dwb) * 2.0
        };
        let series = if size.series == 0.0 || (p.prwg == 0.0 && p.prwb == 0.0) {
            Dual::constant(size.series)
        } else {
            release.series_factor(drive * p.prwg + root * p.prwb) * size.series
        };
        Self { width: release.width(width), series }
    }
}

/// Output voltage by which the current grows with `rest`, the part of the
/// drain voltage that is not across the channel.
fn output(size: &Size, body: &Body, at: &Saturating, saturation: ByBias, rest: ByBias) -> ByBias {
    let p = &size.p;
    let Saturating { critical, drive, thermal_drive, bulk_charge, .. } = *at;
    let relative = drive / critical;
    // Of channel-length modulation, and of the barrier that the drain lowers.
    let modulation = if rest.value > 1e-10 {
        (relative / bulk_charge + 1.0) * rest * (size.length / (p.pclm * size.field_length))
    } else {
        Dual::constant(LARGEST)
    };
    let lowering = if size.output_lowering > 0.0 {
        let factor = lift(body.release.factor(body.voltage * p.pdiblb));
        let sum = (thermal_drive + bulk_charge * saturation) * factor * size.output_lowering;
        thermal_drive * thermal_drive / sum
    } else {
        Dual::constant(LARGEST)
    };
    let both = modulation * lowering / (modulation + lowering);
    at.early(critical, saturation) + body.release.factor(relative * p.pvag) * both
}

/// Output voltage of the substrate current that raises the output conductance.
fn heated_output(size: &Size, rest: ByBias) -> ByBias {
    let p = &size.p;
    if p.pscbe2 <= 0.0 {
        return Dual::constant(LARGEST);
    }
    let largest = size.length / p.pscbe2;
    let onset = p.pscbe1 * size.field_length;
    if rest.value > onset / LARGEST_EXPONENT {
        (onset / rest).exp() * largest
    } else {
        Dual::constant(LARGEST * largest)
    }
}

/// Substrate current by the current of the channel.
fn ionisation(size: &Size, rest: ByBias) -> ByBias {
    let p = &size.p;
    let coefficient = p.alpha0 + p.alpha1 * size.length;
    if coefficient <= 0.0 || p.beta0 <= 0.0 {
        return Dual::constant(0.0);
    }
    let share = if rest.value > p.beta0 / LARGEST_EXPONENT {
        (-p.beta0 / rest).exp()
    } else {
        Dual::constant(SMALLEST)
    };
    rest * share * (coefficient / size.length)
}
