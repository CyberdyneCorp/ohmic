//! What follows from the size and the temperature of a transistor.
//!
//! Derived from `hsmhv2temp_eval.h` and `hsmhv2temp_eval_rdri.h` of HiSIM_HV
//! 2.2.0 of Hiroshima University and STARC, and changed; see `NOTICE.md`.

use ohmic_models::kit::Dual;

use super::card::Card;
use super::parameters::Sized;
use super::size::Size;
use crate::common::constants::{BOLTZMANN, CHARGE, INTRINSIC, SILICON};
use crate::common::{SMALL, lower};

/// Makes a struct of values that follow the temperature.
macro_rules! warm_values {
    ($( $(#[$note:meta])* $field:ident, )*) => {
        /// Values at the temperature of the transistor, which it may raise itself.
        #[derive(Clone, Copy, Debug)]
        pub(super) struct Heat<const N: usize> { $( $(#[$note])* pub(super) $field: Dual<N>, )* }

        impl<const N: usize> Heat<N> {
            /// The same by other controls, where those of now have these positions.
            pub(super) fn lift<const M: usize>(&self, positions: [usize; N]) -> Heat<M> {
                Heat { $( $field: self.$field.lift(positions), )* }
            }

            /// The same by the controls of its own controls.
            pub(super) fn compose<const M: usize>(&self, inner: &[Dual<M>; N]) -> Heat<M> {
                Heat { $( $field: self.$field.compose(inner), )* }
            }
        }
    };
}

warm_values! {
    /// The temperature by that of the parameters.
    ratio,
    rise,
    /// Inverse of the thermal voltage, and the thermal voltage.
    beta,
    volts,
    /// Band gap in electronvolts, and that for tunnelling to the powers 1/2 and 3/2.
    gap,
    tunnel_root,
    tunnel_cube,
    /// Intrinsic carrier density per cubic metre.
    intrinsic,
    /// Resistance of the phonons to the mobility: `mphn0`.
    phonon,
    /// Overlap of the pockets in volts: `ptovr`.
    pocket_overlap,
    velocity,
    /// How the drain voltage weakens the field across the channel: `ninvd`.
    by_drain,
    /// `cnst0` and `cnst1`.
    charge,
    minority,
    /// Twice the Fermi potential.
    bulk_potential,
    /// The constants of the charge below the overlaps with source and drain.
    source_overlap,
    drain_overlap,
    /// `costi0` and `costi1`.
    isolation_charge,
    isolation_minority,
    /// `rs`, `rd`, `rsvd` and `rdvd` in ohm metres.
    source_series,
    drain_series,
    source_series_by_drain,
    drain_series_by_drain,
    /// `rdrmue`, `rdrvmax` and `rdrbb`.
    drift_mobility,
    drift_velocity,
    drift_exponent,
    /// `Pb2n`, `Vbipn`, `depmphn0` and `depvmax`, with `codep=1`.
    doped_potential,
    doped_built_in,
    doped_phonon,
    doped_velocity,
}

/// What does not follow the heat of the transistor itself.
#[derive(Clone, Copy, Debug)]
pub(super) struct Ambient {
    /// `powrat`.
    pub(super) power_share: f64,
    /// Of the heat, in kelvin per watt.
    pub(super) resistance: f64,
}

/// Band gap at the temperature of the parameters, as the original has it: with
/// fixed coefficients in place of `bgtmp1` and `bgtmp2`.
pub(super) fn nominal_gap(p: &Sized, nominal: f64) -> f64 {
    p.eg0 - nominal * (90.25e-6 + nominal * 1e-7)
}

/// The factor `1 + first (T - tnom) + second (T² - tnom²)`, and with `base` in
/// place of one.
fn grown<const N: usize>(
    base: f64,
    [first, second]: [f64; 2],
    kelvin: Dual<N>,
    nominal: f64,
) -> Dual<N> {
    base + first * (kelvin - nominal) + second * (kelvin.square() - nominal * nominal)
}

/// The slowing of the fastest carriers with the temperature.
fn slowed<const N: usize>(ratio: Dual<N>, by: f64) -> Dual<N> {
    1.8 + 0.4 * ratio + 0.1 * ratio.square() - by * (1.0 - ratio)
}

impl Ambient {
    /// At `kelvin` around the transistor.
    pub(super) fn new(card: &Card, p: &Sized, size: &Size, kelvin: f64) -> Self {
        let plain = &card.plain;
        let at = Dual::<0>::constant(kelvin);
        let by = |base, slopes| grown(base, slopes, at, card.nominal).value;
        let share = by(p.powrat, [plain.prattemp1, plain.prattemp2]);
        let share = crate::common::under(crate::common::above(share, 0.0, 0.05), 1.0, 0.05);
        let resistance = by(p.rth0, [plain.rthtemp1, plain.rthtemp2]) * size.heating.resistance;
        Self { power_share: share, resistance }
    }
}

impl<const N: usize> Heat<N> {
    /// The values at `kelvin`, for a transistor in surroundings with `ambient`.
    pub(super) fn new(card: &Card, p: &Sized, size: &Size, kelvin: Dual<N>, ambient: f64) -> Self {
        let (plain, nominal) = (&card.plain, card.nominal);
        let outside = Dual::constant(ambient);
        let choice = card.choices.heat_dependence;
        let ratio = kelvin / nominal;
        let at_nominal = nominal_gap(p, nominal);
        let gap = grown(at_nominal, [-p.bgtmp1, -p.bgtmp2], kelvin, nominal);
        let beta = CHARGE / (BOLTZMANN * kelvin);
        let volts = kelvin * (BOLTZMANN / CHARGE);
        let gap_then = at_nominal / 2.0 * CHARGE / (BOLTZMANN * nominal);
        let intrinsic = INTRINSIC * ratio.powf(1.5) * (gap_then - gap / 2.0 * beta).exp();
        let (now, then) = (kelvin.recip(), 1.0 / nominal);
        let barrier = at_nominal
            + plain.egig
            + plain.igtemp2 * (now - then)
            + plain.igtemp3 * (now.square() - then * then);
        let barrier = if barrier.value > SMALL { barrier } else { Dual::constant(SMALL) };
        let tunnel_root = barrier.sqrt();
        let doping = if card.choices.depletion { plain.ndepm } else { size.doping };
        let charge = |doping: f64| (2.0 * SILICON * CHARGE * doping * volts).sqrt();
        let share = |doping: f64| (intrinsic / doping).square();
        let warm = if choice == 2 { kelvin } else { outside };
        let velocity = grown(1.0, [plain.vmaxt1, plain.vmaxt2], warm, nominal);
        let series = Self::series(card, p, size, [kelvin, outside]);
        let doped = |doping: f64| volts * (doping / intrinsic).ln();
        Self {
            ratio,
            rise: kelvin - nominal,
            beta,
            volts,
            gap,
            tunnel_root,
            tunnel_cube: barrier * tunnel_root,
            intrinsic,
            phonon: ratio.powf(p.muetmp) / size.mobility.phonon,
            pocket_overlap: size.pocket_overlap * volts,
            velocity: size.velocity * p.vmax / slowed(ratio, p.vtmp) * velocity,
            by_drain: size.mobility.by_drain
                * grown(1.0, [plain.ninvdt1, plain.ninvdt2], warm, nominal),
            charge: charge(doping),
            minority: share(doping),
            bulk_potential: 2.0 * doped(size.doping),
            source_overlap: charge(p.novers),
            drain_overlap: charge(p.nover),
            isolation_charge: charge(p.nsti),
            isolation_minority: share(p.nsti),
            source_series: series[0],
            drain_series: series[1],
            source_series_by_drain: series[2],
            drain_series_by_drain: series[3],
            drift_mobility: plain.rdrmue * size.drift.mobility / ratio.powf(plain.rdrmuetmp),
            drift_velocity: plain.rdrvmax * size.drift.velocity / slowed(ratio, plain.rdrvtmp),
            drift_exponent: plain.rdrbb + plain.rdrbbtmp * (kelvin - nominal),
            doped_potential: 2.0 * doped(plain.ndepm),
            doped_built_in: doped(plain.ndepm) + doped(size.doping),
            doped_phonon: ratio.powf(plain.depmuetmp) / plain.depmueph1,
            doped_velocity: plain.depvmax / slowed(ratio, plain.depvtmp),
        }
    }

    /// `rs`, `rd`, `rsvd` and `rdvd` for the temperatures of the transistor and
    /// around it.
    fn series(card: &Card, p: &Sized, size: &Size, [own, outside]: [Dual<N>; 2]) -> [Dual<N>; 4] {
        let (plain, series) = (&card.plain, &size.series);
        let choice = card.choices.heat_dependence;
        let at = |base: f64, slopes: [f64; 2], factor: f64, kelvin: Dual<N>| {
            if base <= 0.0 {
                return Dual::constant(0.0);
            }
            let value = grown(base, slopes, kelvin, card.nominal) * factor;
            lower(value, 5e-3 * base, 1e-2 * base)
        };
        let by = [plain.rdtemp1, plain.rdtemp2];
        let kelvin = if choice == 1 { outside } else { own };
        let first = [p.rs, p.rd].into_iter().zip(series.factors);
        let by_drain = [plain.rdvdtemp1, plain.rdvdtemp2];
        let warm = if choice >= 2 { own } else { outside };
        let mut found = [Dual::constant(0.0); 4];
        for (value, (base, factor)) in found.iter_mut().zip(first) {
            *value = at(base, by, factor, kelvin);
        }
        for (value, factor) in found[2..].iter_mut().zip(series.by_drain) {
            *value = at(p.rdvd, by_drain, factor, warm);
        }
        found
    }
}
