//! How far the voltages of the bulk count.
//!
//! Derived from `hsm2eval.c` of HiSIM2 2.8.0 of Hiroshima University and STARC,
//! and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::card::Card;
use super::law::{Law, Volts};
use crate::common::flattened;

/// The most negative voltage of the bulk that the equations take. What is beyond
/// is continued by lines.
pub(super) const LOWEST: f64 = -10.5;

/// The voltage from which that of the bulk bends, and the one it never reaches.
#[derive(Clone, Copy, Debug)]
pub(super) struct Bound {
    from: f64,
    most: f64,
}

/// A voltage of the bulk bent below the bound, and the derivative of that by the
/// voltage.
pub(super) fn bent<const N: usize>(bulk: Dual<N>, bound: Bound) -> (Dual<N>, Dual<N>) {
    flattened(bulk, Dual::constant(bound.from), Dual::constant(bound.most))
}

impl Law {
    /// Where the voltage of the bulk bends.
    pub(super) fn bound(&self, card: &Card) -> Bound {
        let lowest = self
            .heat
            .bulk_potential
            .min(self.size.bulk_potential)
            .min(self.size.substrate_potential);
        let most = (lowest - card.plain.vzadd0).min(0.8);
        Bound { from: (0.5 * most).min(0.4), most }
    }

    /// The voltages that the equations take in place of these.
    pub(super) fn confined<const N: usize>(
        &self,
        card: &Card,
        [gate, drain, bulk]: [Dual<N>; 3],
    ) -> Volts<N> {
        let (bulk, follows) = bent(bulk, self.bound(card));
        Volts { gate, drain, bulk, follows }
    }
}
