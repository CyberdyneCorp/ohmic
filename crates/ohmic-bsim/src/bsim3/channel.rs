//! The current of the channel and the substrate current of impact ionisation.
//!
//! Derived from `b3ld.c` of BSIM3 3.3.0 of the UC Berkeley BSIM Research
//! Group, and changed; see `NOTICE.md`. Versions 3.2 to 3.2.4 have the same
//! currents.
//!
//! Voltages are seen from the end that acts as the source, so `vds >= 0`.
//! Quantities that only the body voltage changes carry one derivative.

use ohmic_models::kit::Dual;

use super::card::Card;
use super::size::Size;
use crate::common::constants::{CHARGE, SILICON};
use crate::common::exp_clamped;

/// `exp(34)` and `exp(-34)` as rounded in the original. The first also stands
/// for an output voltage that has no effect.
const HIGH: f64 = 5.834_617_425e14;
const LOW: f64 = 1.713_908_431e-15;
/// Largest exponent.
const LARGEST: f64 = 34.0;

/// A function of the body voltage.
type ByBody = Dual<1>;
/// A function of the gate, drain and body voltage above the acting source.
pub(super) type ByBias = Dual<3>;

/// Makes a function of the body voltage one of the bias.
pub(super) fn lifted(quantity: ByBody) -> ByBias {
    Dual { value: quantity.value, slope: [0.0, 0.0, quantity.slope[0]] }
}

/// `1 + x`, bent above `x = -0.9` so that it stays positive.
fn above_a_tenth<const N: usize>(x: Dual<N>) -> Dual<N> {
    if x.value >= -0.9 { x + 1.0 } else { (x + 0.8) / (x * 20.0 + 17.0) }
}

/// `1 + x`, bent above `x = -0.5` so that it stays above 3/8.
fn above_a_half<const N: usize>(x: Dual<N>) -> Dual<N> {
    if x.value >= -0.5 { x + 1.0 } else { (x * 3.0 + 1.0) / (x * 8.0 + 3.0) }
}

/// `x`, bent below 0.1 so that it stays positive.
fn at_least_a_tenth<const N: usize>(x: Dual<N>) -> Dual<N> {
    if x.value >= 0.1 { x } else { (0.2 - x) / (3.0 - x * 20.0) }
}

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
}

impl Body {
    fn new(size: &Size, body: f64) -> Self {
        let p = &size.p;
        let voltage = Self::bounded(size, body);
        let (surface, root_surface) = Self::surface(size, voltage);
        let depletion = root_surface * (size.depletion / size.root_surface);
        let reach = depletion.sqrt() * size.characteristic;
        let half_length = 0.5 * size.length;
        let short = lowering(half_length * p.dvt1, reach * above_a_half(voltage * p.dvt2));
        let mut threshold =
            root_surface * size.k1 - voltage * size.k2 - short * (p.dvt0 * size.barrier)
                + voltage * (p.k3b * size.narrow_width() + p.kt2 * size.rise)
                + (size.threshold - p.k1 * size.root_surface
                    + p.k3 * size.narrow_width()
                    + size.fixed_shift());
        if p.dvt0w != 0.0 {
            let narrow = above_a_half(voltage * p.dvt2w);
            let narrow = lowering(half_length * p.dvt1w * size.width, reach * narrow);
            threshold = threshold - narrow * (p.dvt0w * size.barrier);
        }
        let lowering = voltage * p.etab + p.eta0;
        let lowering = if lowering.value >= 1e-4 {
            lowering
        } else {
            (2e-4 - lowering) / (3.0 - lowering * 2e4)
        };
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
            bulk_factor: above_a_tenth(voltage * p.keta).recip(),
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
        lifted(self.threshold) - lifted(self.barrier_lowering) * drain
    }

    /// Coefficient of the bulk charge with this gate drive.
    fn bulk_charge_at(&self, drive: ByBias) -> ByBias {
        let coefficient = lifted(self.bulk_charge) - lifted(self.bulk_charge_by_gate) * drive;
        at_least_a_tenth(coefficient) * lifted(self.bulk_factor)
    }

    /// The same without gate drive, for the charges.
    pub(super) fn bulk_charge_at_rest(&self) -> ByBody {
        at_least_a_tenth(self.bulk_charge) * self.bulk_factor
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

/// The gate voltage without what falls in a depleted gate of polysilicon.
fn effective_gate(size: &Size, gate: f64) -> Dual<1> {
    let doping = size.p.ngate;
    let [gate] = Dual::variables([gate]);
    let onset = size.flat_band + size.surface;
    if !(doping > 1e18 && doping < 1e25 && gate.value > onset) {
        return gate;
    }
    let oxide = size.oxide_capacitance;
    let scale = 1e6 * CHARGE * SILICON * doping / (oxide * oxide);
    let field = (((gate - onset) * (2.0 / scale) + 1.0).sqrt() - 1.0) * scale;
    let fallen = field * field * (0.5 / scale);
    // At most the band gap falls.
    let rest = 1.12 - 0.05 - fallen;
    let fallen = 1.12 - (rest + (rest * rest + 0.224).sqrt()) * 0.5;
    gate - fallen
}

/// The gate voltage above threshold `above`, continued below it so that the
/// same equations give the subthreshold current. `scale` is `n kT/q`.
fn effective_drive(size: &Size, above: ByBias, scale: ByBias) -> ByBias {
    let twice = scale * 2.0;
    let exponent = above / twice;
    let ratio = size.thermal * size.depletion_capacitance / size.oxide_capacitance;
    let below = (2.0 * size.p.voff - above) / twice;
    if exponent.value > LARGEST {
        above
    } else if below.value > LARGEST {
        ((above - size.p.voff) / scale).exp() * ratio
    } else {
        twice * softplus(exponent) / (twice * below.exp() / ratio + 1.0)
    }
}

impl Channel {
    /// Evaluates at `vgs`, `vds >= 0` and `vbs`.
    pub(super) fn new(card: &Card, size: &Size, [vgs, vds, vbs]: [f64; 3]) -> Self {
        let body = Body::new(size, vbs);
        let gate = effective_gate(size, vgs).lift::<3>([0]);
        let drain = Dual { value: vds, slope: [0.0, 1.0, 0.0] };
        let threshold = body.threshold_at(drain);
        let emission = above_a_half(lifted(body.emission) + lifted(body.emission_by_drain) * drain);
        let drive = effective_drive(size, gate - threshold, emission * size.thermal);
        let reduction = mobility_reduction(card, size, drive, threshold, &body);
        let mobility = size.mobility / reduction;
        let bulk_charge = body.bulk_charge_at(drive);
        let ends = Ends::new(size, drive, &body);
        let field = Field::new(card, size, reduction, drive, &ends);
        let saturation = field.saturation(bulk_charge);
        let across = across_channel(size, saturation, drain);
        let rest = Dual { value: vds - across.value, slope: (drain - across).slope };
        let output = field.output(size, &body, bulk_charge, saturation, rest);
        let gain = mobility * ends.width * (size.oxide_capacitance / size.length);
        let sheet = drive * (1.0 - bulk_charge * across / field.reach * 0.5);
        let conductance = gain * sheet / (across / field.critical + 1.0);
        let current = conductance * across / (conductance * ends.series + 1.0);
        let current = current * (rest / output + 1.0);
        let substrate = ionisation(size, rest) * current;
        Self {
            gate,
            threshold,
            emission,
            drive,
            mobility,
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
    let linear = || lifted(body.voltage * p.uc + p.ua);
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
            field * (field * p.ub + p.ua) * lifted(body.voltage * p.uc + 1.0)
        }
    };
    if loss.value >= -0.8 { loss + 1.0 } else { (loss + 0.6) / (loss * 10.0 + 7.0) }
}

/// Width of the channel and resistance of its lightly doped ends.
struct Ends {
    width: ByBias,
    series: ByBias,
}

impl Ends {
    fn new(size: &Size, drive: ByBias, body: &Body) -> Self {
        let p = &size.p;
        let root = lifted(body.root_surface - size.root_surface);
        let width = if p.dwg == 0.0 && p.dwb == 0.0 {
            Dual::constant(size.width)
        } else {
            size.width - (drive * p.dwg + root * p.dwb) * 2.0
        };
        let series = if size.series == 0.0 || (p.prwg == 0.0 && p.prwb == 0.0) {
            Dual::constant(size.series)
        } else {
            above_a_tenth(drive * p.prwg + root * p.prwb) * size.series
        };
        Self {
            width: if width.value < 2e-8 {
                (4e-8 - width) * 2e-8 / (6e-8 - width * 2.0)
            } else {
                width
            },
            series,
        }
    }
}

/// How the current saturates.
struct Field {
    /// Voltage across the channel at which the velocity saturates.
    critical: ByBias,
    /// Gate drive, and that plus `2 kT/q`.
    drive: ByBias,
    reach: ByBias,
    /// `W vsat Cox Rds`.
    loss: ByBias,
    /// `2 / lambda - 1`, where `lambda` is 1 if the velocity saturates fully,
    /// and `lambda` itself.
    extent: ByBias,
    lambda: ByBias,
}

impl Field {
    fn new(card: &Card, size: &Size, reduction: ByBias, drive: ByBias, ends: &Ends) -> Self {
        let lambda = non_saturation(size, drive);
        let charge = size.velocity * card.oxide_capacitance();
        Self {
            critical: reduction * (2.0 * size.velocity * size.length / size.mobility),
            drive,
            reach: drive + 2.0 * size.thermal,
            loss: ends.width * ends.series * charge,
            extent: 2.0 / lambda - 1.0,
            lambda,
        }
    }

    /// Drain voltage at which the current saturates.
    fn saturation(&self, bulk_charge: ByBias) -> ByBias {
        let Self { critical, reach, loss, extent, lambda, .. } = *self;
        let linear = bulk_charge * critical;
        if loss.value == 0.0 && lambda.value == 1.0 {
            return critical * reach / (linear + reach);
        }
        // The smaller root of `a v² - 2 b v + 2 c = 0`.
        let resistive = bulk_charge * loss;
        let a = bulk_charge * 2.0 * (resistive - 1.0 + lambda.recip());
        let b = reach * extent + linear + reach * resistive * 3.0;
        let c = reach * (critical + reach * loss * 2.0);
        (b - (b * b - a * c * 2.0).sqrt()) / a
    }

    /// Output voltage by which the current grows with `rest`, the part of the
    /// drain voltage that is not across the channel.
    fn output(
        &self,
        size: &Size,
        body: &Body,
        bulk_charge: ByBias,
        saturation: ByBias,
        rest: ByBias,
    ) -> ByBias {
        let p = &size.p;
        let Self { critical, drive, reach, loss, extent, .. } = *self;
        let slope = 1.0 - bulk_charge * saturation / reach * 0.5;
        let at_edge =
            (critical + saturation + loss * drive * slope * 2.0) / (extent + loss * bulk_charge);
        let relative = drive / critical;
        // Of channel-length modulation, and of the barrier that the drain lowers.
        let modulation = if rest.value > 1e-10 {
            (relative / bulk_charge + 1.0) * rest * (size.length / (p.pclm * size.field_length))
        } else {
            Dual::constant(HIGH)
        };
        let lowering = if size.output_lowering > 0.0 {
            let factor = lifted(above_a_tenth(body.voltage * p.pdiblb));
            reach * reach / ((reach + bulk_charge * saturation) * factor * size.output_lowering)
        } else {
            Dual::constant(HIGH)
        };
        let both = modulation * lowering / (modulation + lowering);
        at_edge + above_a_tenth(relative * p.pvag) * both
    }
}

/// `lambda`: below 1 the current does not saturate fully.
fn non_saturation(size: &Size, drive: ByBias) -> ByBias {
    let (by_drive, constant) = (size.p.a1, size.p.a2);
    if by_drive == 0.0 {
        return Dual::constant(constant);
    }
    if by_drive > 0.0 {
        let room = 1.0 - constant;
        let left = room - drive * by_drive - 1e-4;
        1.0 - (left + (left * left + 4e-4 * room).sqrt()) * 0.5
    } else {
        let left = drive * by_drive + constant - 1e-4;
        (left + (left * left + 4e-4 * constant).sqrt()) * 0.5
    }
}

/// The part of the drain voltage across the channel: `drain`, and smoothly the
/// saturation voltage above that. Exactly zero without drain voltage.
fn across_channel(size: &Size, saturation: ByBias, drain: ByBias) -> ByBias {
    let delta = size.p.delta;
    let below = saturation - drain - delta;
    let across = saturation - (below + (below * below + saturation * (4.0 * delta)).sqrt()) * 0.5;
    if drain.value == 0.0 {
        return Dual { value: 0.0, slope: [0.0, across.slope[1], 0.0] };
    }
    Dual { value: across.value.min(drain.value), slope: across.slope }
}

/// Output voltage of the substrate current that raises the output conductance.
fn heated_output(size: &Size, rest: ByBias) -> ByBias {
    let p = &size.p;
    if p.pscbe2 <= 0.0 {
        return Dual::constant(HIGH);
    }
    let largest = size.length / p.pscbe2;
    let onset = p.pscbe1 * size.field_length;
    if rest.value > onset / LARGEST {
        (onset / rest).exp() * largest
    } else {
        Dual::constant(HIGH * largest)
    }
}

/// Substrate current by the current of the channel.
fn ionisation(size: &Size, rest: ByBias) -> ByBias {
    let p = &size.p;
    let coefficient = p.alpha0 + p.alpha1 * size.length;
    if coefficient <= 0.0 || p.beta0 <= 0.0 {
        return Dual::constant(0.0);
    }
    let share =
        if rest.value > p.beta0 / LARGEST { (-p.beta0 / rest).exp() } else { Dual::constant(LOW) };
    rest * share * (coefficient / size.length)
}
