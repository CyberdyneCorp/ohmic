//! The resistances of source and drain, with their drift regions.
//!
//! Derived from `hsmhv2eval.c` and `hsmhv2eval_rdrift.c` of HiSIM_HV 2.2.0 of
//! Hiroshima University and STARC, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::card::{Card, Resistances};
use super::evaluation::Place;
use super::law::Law;
use super::overlap::Overlap;
use super::thermal::Heat;
use crate::common::constants::{CHARGE, ROUNDING, SILICON};
use crate::common::{SMALL, above_limit, above_zero, below_by, upper};

/// The least resistance in ohm.
const LEAST: f64 = 1e-4;
/// Bends of a resistance in ohm metres.
const SMALL_BEND: f64 = 1e-4;
const LARGE_BEND: f64 = 5e-7;

/// The voltages outside from the end that acts as the source there.
struct Outside<const N: usize> {
    /// With the addition that makes them symmetric.
    drain: Dual<N>,
    gate: Dual<N>,
    bulk: Dual<N>,
    substrate: Dual<N>,
    is_reversed: bool,
}

impl<const N: usize> Outside<N> {
    fn new(card: &Card, place: &Place<N>) -> Self {
        let [source, drain] = place.outer;
        let is_reversed = drain.value < source.value;
        let (source, drain) = if is_reversed { (drain, source) } else { (source, drain) };
        let extra = Law::addition(card, drain - source);
        Self {
            drain: drain - source + 2.0 * extra,
            gate: place.gate - source + extra,
            bulk: place.bulk - source + extra,
            substrate: place.substrate - source,
            is_reversed,
        }
    }
}

impl Law {
    /// Resistances of source and drain in ohm, for one transistor of
    /// `multiplier`. `below` is the layer below the overlap with the drain.
    pub(super) fn series<const N: usize>(
        &self,
        card: &Card,
        heat: &Heat<N>,
        place: &Place<N>,
        below: Option<&Overlap<N>>,
        multiplier: f64,
    ) -> [Dual<N>; 2] {
        let sheet = self.size.series.sheet;
        let found = match self.resistances(card) {
            Resistances::Outer | Resistances::Both => {
                let outside = Outside::new(card, place);
                let mut ohm = self.outer(card, heat, &outside, place.has_substrate);
                if place.has_substrate && !card.choices.symmetric {
                    ohm[1] = ohm[1] * self.narrowed(card, &outside);
                }
                [0, 1].map(|end| ohm[end] / self.size.drift_width + sheet[end])
            }
            Resistances::Drift => {
                let mut ohm = self.drift_region(card, heat, place, below);
                if place.has_substrate {
                    ohm = ohm * self.narrowed(card, &Outside::new(card, place));
                }
                [Dual::constant(sheet[0]), ohm + sheet[1]]
            }
            _ => sheet.map(Dual::constant),
        };
        let least = LEAST * multiplier;
        found.map(|ohm| if ohm.value < least { Dual::constant(least) } else { ohm })
    }

    /// Whether source and drain have a resistance at all.
    pub(super) fn has_series(&self, card: &Card) -> [bool; 2] {
        let sheet = self.size.series.sheet.map(|ohm| ohm > 0.0);
        let factors = self.size.series.factors;
        let resistances = self.resistances(card);
        if resistances == Resistances::Drift {
            return [sheet[0], true];
        }
        let ohm = [self.p.rs, self.p.rd + self.p.rdvd];
        [0, 1].map(|end| resistances.are_outer() && (sheet[end] || ohm[end] * factors[end] > 0.0))
    }

    /// Those that depend on the voltages outside: `corsrd=1`, in ohm metres.
    fn outer<const N: usize>(
        &self,
        card: &Card,
        heat: &Heat<N>,
        outside: &Outside<N>,
        has_substrate: bool,
    ) -> [Dual<N>; 2] {
        let plain = &card.plain;
        let fixed = [heat.source_series, heat.drain_series];
        let by_drain = [heat.source_series_by_drain, heat.drain_series_by_drain];
        let acts = usize::from(!outside.is_reversed);
        let depends = has_substrate
            || by_drain.iter().any(|ohm| ohm.value > 0.0)
            || self.p.rdvg11 > 0.0
            || self.p.rdvb > 0.0;
        if !depends {
            return fixed;
        }
        std::array::from_fn(|end| {
            // Without symmetry only the drain has a drift region.
            if end == 0 && !card.choices.symmetric {
                return fixed[0];
            }
            let volts =
                if end == acts { outside.drain } else { Dual::constant(2.0 * plain.vzadd0) };
            let ohm = fixed[end] + by_drain[end] * volts;
            if ohm.value <= 0.0 {
                return Dual::constant(0.0);
            }
            let by_gate = self.p.rdvg11 * (1.0 - outside.gate / (plain.rdvg12 + SMALL));
            let bent = above_limit(ohm * (1.0 + by_gate), ohm, SMALL_BEND);
            let bent = upper(bent, ohm * (1.0 + self.p.rdvg11), LARGE_BEND);
            bent * (above_zero(1.0 - self.p.rdvb * outside.bulk, 1e-6) + SMALL)
        })
    }

    /// How much the depletion from the substrate narrows the drift region.
    fn narrowed<const N: usize>(&self, card: &Card, outside: &Outside<N>) -> Dual<N> {
        let (plain, nover) = (&card.plain, self.p.nover);
        let sum = plain.nsubsub + nover;
        if nover * sum <= 0.0 {
            return Dual::constant(1.0);
        }
        let volts = plain.vbisub - plain.rdvdsub * outside.drain - plain.rdvsub * outside.substrate;
        let volts = above_zero(volts, 10.0) + ROUNDING;
        let factor = 2.0 * SILICON / CHARGE * plain.nsubsub / (nover * sum);
        let depth = (factor * volts).sqrt() + SMALL;
        let depth = upper(depth, Dual::constant(plain.ddrift), 0.1 * plain.ddrift);
        self.size.drift.length / (above_zero(plain.ddrift - depth, 1e-9) + ROUNDING)
    }

    /// That of the drift region by its own physics, in ohm: `cordrift=1`.
    fn drift_region<const N: usize>(
        &self,
        card: &Card,
        heat: &Heat<N>,
        place: &Place<N>,
        below: Option<&Overlap<N>>,
    ) -> Dual<N> {
        let (plain, size) = (&card.plain, &self.size.drift);
        let across = place.outer[1] - place.inner[1];
        let sign = if across.value < 0.0 { -1.0 } else { 1.0 };
        let across = across * sign;
        let across = across + 2.0 * Self::addition(card, across);
        let ratio = heat.drift_mobility / heat.drift_velocity * across / size.length;
        let slowed = {
            let raised = (heat.drift_exponent * ratio.ln()).exp();
            ((1.0 + raised).ln() / heat.drift_exponent).exp()
        };
        let none = Dual::constant(0.0);
        let (gathered, potential) =
            below.map_or((none, none), |layer| (layer.depleted, layer.potential));
        let lifted = plain.rdrcar * (1.0 - (1.0 + ratio).recip()) * sign * across
            / (size.length - plain.rdrdl2);
        let carriers = self.p.nover * (1.0 + lifted) - gathered / CHARGE * plain.rdrqover;
        let depth = self.drift_depth(card, place, potential);
        let conductance =
            CHARGE / (size.length + plain.rdrdl1) * depth * heat.drift_mobility / slowed * carriers;
        let ohm = if conductance.value <= 0.0 {
            Dual::constant(1.0 / ROUNDING)
        } else {
            conductance.recip()
        };
        let ohm = ohm / self.size.drift_width;
        // The limit comes in steps of a thousand ohm.
        below_by(ohm, Dual::constant(1e6), 1e3, 4)
    }

    /// The depth in which the current flows: `Xov`.
    fn drift_depth<const N: usize>(
        &self,
        card: &Card,
        place: &Place<N>,
        potential: Dual<N>,
    ) -> Dual<N> {
        let (plain, size) = (&card.plain, &self.size.drift);
        let below_gate = above_zero(-potential, 1e-2) + ROUNDING;
        let below_gate = (size.below_gate * below_gate).sqrt();
        let junction = place.inner[1] - place.bulk + plain.vbi;
        let junction = (size.at_junction * (above_zero(junction, 1e-2) + ROUNDING)).sqrt();
        let most = plain.xldld;
        let junction = upper(junction, Dual::constant(most), 1e-2 * most);
        let whole = size.depth;
        let taken = whole / (plain.rdrdjunc + ROUNDING) * below_gate + whole / most * junction;
        above_zero(whole - plain.rdrcx * taken, (1.0 - plain.rdrcx) * whole / 100.0)
    }

    /// The current with the resistance that the formula for it has: `corsrd=2`.
    /// `volts` is the voltage of the drain, and `outside` those of gate, drain and
    /// bulk at the terminals.
    pub(super) fn with_resistance<const N: usize>(
        &self,
        card: &Card,
        current: Dual<N>,
        volts: Dual<N>,
        [gate, drain, bulk]: [Dual<N>; 3],
    ) -> Dual<N> {
        /// Keeps the voltage off zero, and up to how many times that a parabola
        /// replaces the power.
        const LEAST_VOLTS: f64 = 1e-12;
        const EDGE: f64 = 20.0;
        let (plain, p) = (&card.plain, &self.p);
        if !self.resistances(card).are_inside() {
            return current;
        }
        let inside = self.size.series.inside;
        let mut ohm = Dual::constant(inside);
        if plain.rd20 > 0.0 {
            let by_gate = p.rd24 * (gate - plain.rd25);
            let bent = above_limit(by_gate, ohm, SMALL_BEND);
            ohm = upper(bent, Dual::constant(inside * (plain.rd20 + 1.0)), SMALL_BEND);
        }
        let drain = if drain.value < 0.0 { Dual::constant(0.0) } else { drain };
        let power = plain.rd21;
        let raised = if drain.value < EDGE * LEAST_VOLTS {
            let root = (EDGE + 1.0).powf(power - 1.0) * LEAST_VOLTS.powf(power);
            let relative = drain / LEAST_VOLTS;
            root * (EDGE + 1.0 - 0.5 * power * EDGE) + 0.5 * power * root / EDGE * relative.square()
        } else {
            (drain + LEAST_VOLTS).powf(power)
        };
        let by_bulk = bulk * p.rd22 * (drain + LEAST_VOLTS).powf(plain.rd22d);
        let ohm = (ohm * raised + by_bulk) / self.size.whole_width;
        current / (1.0 + ohm * current / (volts + LEAST_VOLTS))
    }
}
