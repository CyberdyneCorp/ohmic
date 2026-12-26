//! The current of the channel.
//!
//! Derived from `b4ld.c` and `b4temp.c` of BSIM4 4.8.3, 4.7.0, 4.6.5 and 4.5.0
//! of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::maths::{body_factor, effective_drive, keep_above};
use super::mobility::Mobility;
use super::output::Output;
use super::poly::effective_gate;
use super::saturation::Saturation;
use super::setup::Setup;
use super::threshold::{Body, Threshold, lift};
use crate::common::constants::PI;

/// Lowest bulk charge factor before it is continued.
const LOWEST_BULK_CHARGE: f64 = 0.1;

/// Narrowest channel in metres before the width is continued.
const NARROWEST: f64 = 2e-8;

/// The laws of the channel of one finger.
#[derive(Clone, Debug)]
pub(super) struct Channel {
    pub(super) threshold: Threshold,
    pub(super) gate: Gate,
    subthreshold: Subthreshold,
    shape: Shape,
    bulk_charge: BulkCharge,
    mobility: Mobility,
    centroid: Centroid,
    saturation: Saturation,
    output: Output,
    leff: f64,
    /// Thermal voltage.
    thermal: f64,
}

/// The channel at one bias, seen from the end that acts as the source.
#[derive(Clone, Copy, Debug)]
pub(super) struct Flowing {
    /// Current of one finger in amperes, and the same by `vdseff`.
    pub(super) current: Dual<3>,
    pub(super) per_volt: Dual<3>,
    /// Impact ionisation: from the drain to the bulk, for one finger.
    pub(super) impact: Dual<3>,
    /// Gate voltage without the depletion of the gate, by the gate alone.
    pub(super) gate: Dual<3>,
    pub(super) body: Body,
    pub(super) threshold: Dual<3>,
    pub(super) swing: Dual<3>,
    /// The effective gate voltage above the threshold.
    pub(super) drive: Dual<3>,
    /// Factor of the bulk charge for the capacitances, by the bulk voltage.
    pub(super) bulk_charge: Dual<1>,
    /// The factor of the current, without and with the effect of `keta`.
    pub(super) noise_bulk_charge: f64,
    pub(super) whole_bulk_charge: f64,
    pub(super) vdsat: f64,
    pub(super) vdseff: Dual<3>,
    /// Gain in A/V² without the effects of `vds`.
    pub(super) gain: Dual<3>,
    /// Conductance without the series resistance in S.
    pub(super) conductance: f64,
    /// Mobility in m²/(V s).
    pub(super) mobility: f64,
    /// Field of saturation times the length in volts.
    pub(super) saturation: f64,
    /// Capacitance of oxide and centroid in F/m².
    pub(super) capacitance: f64,
    /// Series resistance inside the channel in ohm.
    pub(super) resistance: f64,
}

/// The gate and its depletion.
#[derive(Clone, Copy, Debug)]
pub(super) struct Gate {
    onset: f64,
    doping: f64,
    permittivity: f64,
    capacitance: f64,
}

impl Gate {
    fn new(setup: &Setup<'_>) -> Self {
        Self {
            onset: setup.vfb + setup.phi,
            doping: setup.p.ngate,
            permittivity: setup.card.oxide.gate,
            capacitance: setup.card.oxide.capacitance,
        }
    }

    /// The gate voltage that reaches the oxide.
    pub(super) fn effective<const N: usize>(&self, gate: Dual<N>) -> Dual<N> {
        effective_gate(gate, self.onset, self.doping, self.permittivity, self.capacitance)
    }
}

/// How the channel turns on.
#[derive(Clone, Copy, Debug)]
pub(super) struct Subthreshold {
    thermal: f64,
    offset: f64,
    /// Capacitance of the oxide by that of the depletion region.
    ratio: f64,
    weight: f64,
}

impl Subthreshold {
    /// For the current.
    pub(super) fn new(setup: &Setup<'_>) -> Self {
        let offset = setup.p.voff + setup.card.channel.voffl / setup.size.leff;
        Self::with(setup, setup.p.minv, offset)
    }

    /// With a moderate inversion `minv` and an offset in volts.
    pub(super) fn with(setup: &Setup<'_>, minv: f64, offset: f64) -> Self {
        Self {
            thermal: setup.thermal,
            offset,
            ratio: setup.card.oxide.capacitance / setup.depletion_capacitance,
            weight: 0.5 + minv.atan() / PI,
        }
    }

    /// The effective gate voltage for `above` volts over the threshold.
    pub(super) fn drive<const N: usize>(&self, above: Dual<N>, swing: Dual<N>) -> Dual<N> {
        effective_drive(above, swing, self.thermal, self.offset, self.ratio, self.weight)
    }
}

/// Width and series resistance.
#[derive(Clone, Copy, Debug)]
struct Shape {
    width: f64,
    /// Changes of the width with gate (m/V) and bulk (m/V½).
    by_gate: f64,
    by_bulk: f64,
    root: f64,
    /// Series resistance and its lowest value in ohm; zero if it lies outside.
    resistance: [f64; 2],
    resistance_by_gate: f64,
    resistance_by_bulk: f64,
}

impl Shape {
    fn new(setup: &Setup<'_>) -> Self {
        let p = &setup.p;
        let inside = !setup.card.choices.outer_resistance;
        Self {
            width: setup.size.weff,
            by_gate: 2.0 * p.dwg,
            by_bulk: 2.0 * p.dwb,
            root: setup.phi.sqrt(),
            resistance: if inside { setup.both_sides } else { [0.0; 2] },
            resistance_by_gate: p.prwg.max(0.0),
            resistance_by_bulk: p.prwb,
        }
    }

    /// Effective width in metres.
    fn width(&self, drive: Dual<3>, root: Dual<1>) -> Dual<3> {
        if self.by_gate == 0.0 && self.by_bulk == 0.0 {
            return keep_above(Dual::constant(self.width), NARROWEST);
        }
        let by_bulk = (root - self.root) * self.by_bulk;
        keep_above(self.width - drive * self.by_gate - lift(by_bulk), NARROWEST)
    }

    /// Series resistance in ohm.
    fn resistance(&self, drive: Dual<3>, root: Dual<1>) -> Dual<3> {
        let [size, lowest] = self.resistance;
        if size == 0.0 {
            return Dual::constant(lowest);
        }
        let by_gate = (drive * self.resistance_by_gate + 1.0).recip();
        let bias = by_gate + lift((root - self.root) * self.resistance_by_bulk);
        (bias + (bias.square() + 0.01).sqrt()) * (0.5 * size) + lowest
    }
}

/// Factor of the bulk charge: how much more bulk charge the drain end has.
#[derive(Clone, Copy, Debug)]
struct BulkCharge {
    leff: f64,
    /// Body effect of first and second order.
    first: f64,
    second: f64,
    /// `4 xj`, for the depth of the depletion region under the root.
    junction: f64,
    a0: f64,
    /// Effect of the width.
    narrow: f64,
    by_gate: f64,
    keta: f64,
    ketac: f64,
}

/// The factor at one bulk voltage.
#[derive(Clone, Copy, Debug)]
struct AtBulk {
    /// Without gate bias, and its fall by volt of gate bias.
    start: Dual<1>,
    fall: Dual<1>,
    /// Factors by `keta` and by `ketac`.
    keta: Dual<1>,
    ketac: Dual<1>,
}

impl BulkCharge {
    fn new(setup: &Setup<'_>, threshold: &Threshold) -> Self {
        let (p, size) = (&setup.p, &setup.size);
        Self {
            leff: size.leff,
            first: 0.5 * threshold.body_effect(),
            second: setup.k2ox - p.k3b * setup.narrow_shift(),
            junction: 4.0 * p.xj,
            a0: p.a0,
            narrow: p.b0 / (size.weff + p.b1),
            by_gate: p.ags * p.a0,
            keta: p.keta,
            ketac: p.ketac,
        }
    }

    fn at(&self, body: &Body) -> AtBulk {
        let bulk = self.first / body.root + self.second;
        let near = self.leff / ((body.depth * self.junction).sqrt() + self.leff);
        let keta = body_factor(body.bulk * self.keta);
        AtBulk {
            start: bulk * (near * self.a0 + self.narrow) + 1.0,
            fall: bulk * near.square() * near * self.by_gate,
            keta,
            ketac: if self.ketac == self.keta { keta } else { body_factor(body.bulk * self.ketac) },
        }
    }
}

/// How far below the surface the charge of the channel lies.
#[derive(Clone, Copy, Debug)]
pub(super) struct Centroid {
    /// Added to the gate voltage in volts.
    onset: f64,
    /// One by the voltage at which the depth is half of its largest value.
    scale: f64,
    exponent: f64,
    /// Capacitance of the oxide, and what the largest depth adds to its inverse.
    capacitance: f64,
    depth: f64,
}

impl Centroid {
    pub(super) fn new(setup: &Setup<'_>) -> Self {
        let oxide = &setup.card.oxide;
        Self {
            onset: (4.0 * setup.body_drop(setup.phi)).max(0.0),
            scale: 1.0 / (2e8 * setup.physical),
            exponent: 0.7 * oxide.bdos,
            capacitance: setup.physical_capacitance,
            depth: oxide.ados * 1.9e-9 * setup.physical_capacitance / oxide.substrate,
        }
    }

    /// Capacitance in F/m² between the gate and the charge.
    pub(super) fn capacitance(&self, drive: Dual<3>) -> Dual<3> {
        let field = ((drive + self.onset) * self.scale).powf(self.exponent) + 1.0;
        self.capacitance * field / (field + self.depth)
    }
}

impl Channel {
    pub(super) fn new(setup: &Setup<'_>) -> Self {
        let threshold = Threshold::new(setup);
        Self {
            gate: Gate::new(setup),
            subthreshold: Subthreshold::new(setup),
            shape: Shape::new(setup),
            bulk_charge: BulkCharge::new(setup, &threshold),
            mobility: Mobility::new(setup),
            centroid: Centroid::new(setup),
            saturation: Saturation::new(setup),
            output: Output::new(setup),
            leff: setup.size.leff,
            thermal: setup.thermal,
            threshold,
        }
    }

    /// The channel for the effective gate voltage `gate`, with the drain
    /// voltage `vds` of zero or more and the bulk voltage `vbs`.
    pub(super) fn at(&self, gate: Dual<3>, vds: Dual<3>, vbs: f64) -> Flowing {
        let body = self.threshold.body(vbs);
        let on = self.threshold.at(&body, vds);
        let drive = self.subthreshold.drive(gate - on.threshold, on.swing);
        let width = self.shape.width(drive, body.root);
        let resistance = self.shape.resistance(drive, body.root);
        let at_bulk = self.bulk_charge.at(&body);
        let plain = lift(at_bulk.start) - lift(at_bulk.fall) * drive;
        let plain = keep_above(plain, LOWEST_BULK_CHARGE);
        let bulk_charge = plain * lift(at_bulk.keta);
        let mobility = self.mobility.at(drive, on.threshold, body.bulk);
        let thermal_drive = drive + 2.0 * self.thermal;
        let limit = self.saturation.at(&super::saturation::Conditions {
            drive,
            thermal_drive,
            vds,
            bulk_charge,
            mobility,
            width,
            resistance,
        });
        let capacitance = self.centroid.capacitance(drive);
        let gain = mobility * capacitance * width / self.leff;
        let triode = 1.0 - limit.vdseff * bulk_charge / thermal_drive * 0.5;
        let conductance = gain * drive * triode / (limit.vdseff / limit.field + 1.0);
        let linear = conductance / (conductance * resistance + 1.0);
        let output = self.output.at(&super::output::Conditions {
            linear,
            drive,
            thermal_drive,
            vds,
            bulk: body.bulk,
            bulk_charge,
            resistance,
            sheet: capacitance * width,
            limit: &limit,
        });
        Flowing {
            current: output.current,
            per_volt: output.per_volt,
            impact: output.impact,
            gate,
            body,
            threshold: on.threshold,
            swing: on.swing,
            drive,
            bulk_charge: keep_above(at_bulk.start, LOWEST_BULK_CHARGE) * at_bulk.ketac,
            noise_bulk_charge: plain.value,
            whole_bulk_charge: bulk_charge.value,
            vdsat: limit.vdsat.value,
            vdseff: limit.vdseff,
            gain,
            conductance: conductance.value,
            mobility: mobility.value,
            saturation: limit.field.value,
            capacitance: capacitance.value,
            resistance: resistance.value,
        }
    }
}
