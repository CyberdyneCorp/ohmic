//! Threshold voltage and subthreshold swing.
//!
//! Derived from `b4ld.c` and `b4temp.c` of BSIM4 4.8.3, 4.7.0, 4.6.5 and 4.5.0
//! of the UC Berkeley BSIM Research Group, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::maths::{LARGEST_EXPONENT, SMALLEST, barrier, barrier_at, keep_above, smooth_max};
use super::setup::{Setup, long_channel_shift, swing};
use crate::common::exp_continued;

/// Positions of the voltages from the end that acts as the source.
pub(super) const GATE: usize = 0;
pub(super) const DRAIN: usize = 1;
pub(super) const BULK: usize = 2;

/// Largest forward bias of the bulk, by the surface potential.
const FORWARD: f64 = 0.95;

/// Quantities that the bulk voltage alone sets.
#[derive(Clone, Copy, Debug)]
pub(super) struct Body {
    /// The bulk voltage between its limits.
    pub(super) bulk: Dual<1>,
    /// Square root of the surface potential above the bulk.
    pub(super) root: Dual<1>,
    /// Depth of the depletion region in metres.
    pub(super) depth: Dual<1>,
}

/// Constants of the threshold.
#[derive(Clone, Debug)]
pub(super) struct Threshold {
    phi: f64,
    lowest_bulk: f64,
    /// Depth of the depletion region without bias, by the root of `phi`.
    depth: f64,
    /// All that does not depend on a voltage.
    constant: f64,
    /// Factor on the bulk voltage, and on the root of the surface potential.
    by_bulk: f64,
    by_root: f64,
    /// Short and narrow channel: exponent for a depth of 1, dependence on the
    /// bulk and size in volts.
    short: [f64; 3],
    narrow: [f64; 3],
    /// Lowering of the barrier by the drain: size, dependence on the bulk
    /// (1/V) and factor for the length.
    barrier: [f64; 3],
    swing: Swing,
    /// Pocket implants: length in metres, exponent (1/V), and the effective
    /// length with the thermal voltage.
    pocket: [f64; 2],
    length: f64,
    pocket_thermal: f64,
    /// Shift in long channels: size and exponent (1/V).
    long: [f64; 2],
}

/// Capacitances of the swing by that of the oxide.
#[derive(Clone, Copy, Debug)]
struct Swing {
    /// Of the depletion region, for a depth of 1 m.
    depletion: f64,
    /// Of source and drain, with the dependence on bulk and drain.
    coupling: [f64; 3],
    traps: f64,
}

/// Threshold and swing at one bias.
#[derive(Clone, Copy, Debug)]
pub(super) struct Drive {
    pub(super) threshold: Dual<3>,
    /// The subthreshold factor `n`.
    pub(super) swing: Dual<3>,
}

impl Threshold {
    pub(super) fn new(setup: &Setup<'_>) -> Self {
        let (card, p, size) = (setup.card, &setup.p, &setup.size);
        let oxide = &card.oxide;
        let warmer = setup.heating.ratio() - 1.0;
        let narrow_width = setup.narrow_shift();
        let lateral = (1.0 + p.lpeb / size.leff).sqrt();
        let root = setup.phi.sqrt();
        let scale = (oxide.substrate / oxide.permittivity * oxide.thickness).sqrt();
        let above_bulk = setup.vbi - setup.phi;
        let old_temperature = card.choices.temperature < 2;
        Self {
            phi: setup.phi,
            lowest_bulk: setup.lowest_bulk,
            depth: setup.depletion / root,
            constant: card.polarity * setup.vth0 - p.k1 * root * lateral
                + p.k3 * narrow_width
                + setup.k1ox * ((1.0 + p.lpe0 / size.leff).sqrt() - 1.0) * root
                + (p.kt1 + p.kt1l / size.leff) * warmer,
            by_bulk: p.k3b * narrow_width + p.kt2 * warmer - setup.k2ox,
            by_root: setup.k1ox * lateral,
            short: [p.dvt1 * size.leff / scale, p.dvt2, p.dvt0 * above_bulk],
            narrow: [p.dvt1w * size.weff * size.leff / scale, p.dvt2w, p.dvt0w * above_bulk],
            barrier: [setup.eta0, p.etab, barrier_at(p.dsub * size.leff / setup.barrier_length())],
            swing: Swing {
                depletion: p.nfactor * oxide.substrate / oxide.capacitance,
                coupling: [p.cdsc, p.cdscb, p.cdscd].map(|c| c / oxide.capacitance),
                traps: p.cit / oxide.capacitance,
            },
            pocket: [p.dvtp0, p.dvtp1],
            length: size.leff,
            pocket_thermal: if old_temperature { setup.thermal } else { setup.nominal_thermal },
            long: [long_channel_shift(setup), 2.0 * p.dvtp4],
        }
    }

    /// What the bulk voltage sets.
    pub(super) fn body(&self, vbs: f64) -> Body {
        let [vbs] = Dual::variables([vbs]);
        let lowest = self.lowest_bulk;
        let above = smooth_max(vbs - lowest - 0.001, -0.004 * lowest) + lowest;
        let highest = FORWARD * self.phi;
        let bulk = highest - smooth_max(highest - above - 0.001, 0.004 * highest);
        let root = (self.phi - bulk).sqrt();
        Body { bulk, root, depth: root * self.depth }
    }

    /// Threshold and swing at the drain voltage `vds`.
    pub(super) fn at(&self, body: &Body, vds: Dual<3>) -> Drive {
        let bulk = body.bulk;
        let depth = body.depth.sqrt();
        let near = |[length, by_bulk, _]: [f64; 3]| {
            barrier((depth * swing(bulk * by_bulk)).recip() * length)
        };
        let short = near(self.short);
        let mut at_rest =
            body.root * self.by_root + bulk * self.by_bulk + self.constant - short * self.short[2];
        if self.narrow[2] != 0.0 {
            at_rest = at_rest - near(self.narrow) * self.narrow[2];
        }
        let [coupling, coupling_bulk, coupling_drain] = self.swing.coupling;
        let own = self.swing.depletion / body.depth
            + short * (bulk * coupling_bulk + coupling)
            + self.swing.traps;
        let swing = swing(lift(own) + lift(short) * vds * coupling_drain);
        let mut threshold = lift(at_rest) - lift(self.lowering(bulk)) * vds;
        if self.pocket[0] > 0.0 {
            threshold = threshold - swing * self.pocket_shift(vds);
        }
        if self.long[0] != 0.0 && self.long[1] != 0.0 {
            let exp = exp_continued(vds * self.long[1]);
            threshold = threshold - (exp - 1.0) / (exp + 1.0) * self.long[0];
        }
        Drive { threshold, swing }
    }

    /// Volts by which a volt at the drain lowers the threshold.
    fn lowering(&self, bulk: Dual<1>) -> Dual<1> {
        let [size, by_bulk, factor] = self.barrier;
        keep_above(bulk * by_bulk + size, 1e-4) * factor
    }

    /// The shift of a long channel with pocket implants, for a swing of 1.
    fn pocket_shift(&self, vds: Dual<3>) -> Dual<3> {
        let exponent = vds * -self.pocket[1];
        let falling = if exponent.value < -LARGEST_EXPONENT {
            Dual::constant(SMALLEST)
        } else {
            exponent.exp()
        };
        let longer = (falling + 1.0) * self.pocket[0] + self.length;
        (self.length / longer).ln() * self.pocket_thermal
    }

    /// Factor on the root of the surface potential, in V½.
    pub(super) fn body_effect(&self) -> f64 {
        self.by_root
    }
}

/// A quantity of the bulk voltage among all three voltages.
pub(super) fn lift(quantity: Dual<1>) -> Dual<3> {
    quantity.lift([BULK])
}
