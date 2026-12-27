#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use super::open::OpenEnd;
use super::*;

/// ngspice takes 120 pi ohms for the vacuum.
const NGSPICE_VACUUM: f64 = 120.0 * PI / VACUUM_IMPEDANCE;

const ALUMINA: Substrate = Substrate {
    permittivity: 9.8,
    height: 0.5e-3,
    thickness: 17e-6,
    loss_tangent: 2e-3,
    resistivity: 0.022e-6,
    roughness: 0.15e-6,
};

fn strip(law: StripLaw, dispersion: Dispersion) -> Microstrip {
    Microstrip::new((law, dispersion), ALUMINA, [0.6e-3, 1e-3])
}

fn coupled(law: CoupledLaw, dispersion: PairDispersion) -> Pair {
    let substrate = Substrate { height: 1e-3, thickness: 0.0, ..ALUMINA };
    Pair::new((law, dispersion), substrate, [1e-3, 0.3e-3, 1e-3])
}

#[track_caller]
fn assert_near(found: f64, expected: f64, tolerance: f64) {
    assert!((found / expected - 1.0).abs() <= tolerance, "{found} instead of {expected}");
}

/// Compares with an impedance and a permittivity that ngspice 47 gives.
#[track_caller]
fn assert_as_in_ngspice(found: Static, [impedance, effective]: [f64; 2], tolerance: f64) {
    assert_near(found.impedance * NGSPICE_VACUUM, impedance, tolerance);
    assert_near(found.effective, effective, tolerance);
}

#[test]
fn single_strips_at_rest_are_those_of_ngspice() {
    let cases = [
        (StripLaw::Hammerstad, [44.3072, 6.55838], [45.8716, 7.24642]),
        (StripLaw::Wheeler, [44.3978, 6.68494], [45.8741, 7.34611]),
        (StripLaw::Schneider, [43.2681, 6.86923], [44.5836, 7.49129]),
    ];
    for (law, rest, fast) in cases {
        let strip = strip(law, Dispersion::Kirschning);
        assert_as_in_ngspice(strip.at(1e6), rest, 2e-5);
        // Here the impedance counts in the formulas themselves.
        assert_as_in_ngspice(strip.at(20e9), fast, 3e-4);
    }
}

/// Without `disp=2`, where a bracket of the formula differs in ngspice.
#[test]
fn single_strips_change_with_the_frequency_as_in_ngspice() {
    let cases = [
        (Dispersion::Kobayashi, [44.3072, 7.23667]),
        (Dispersion::Hammerstad, [47.6694, 7.31627]),
        (Dispersion::Getsinger, [43.3724, 7.34676]),
        (Dispersion::Schneider, [43.2154, 6.89396]),
        (Dispersion::Pramanick, [47.9084, 7.13272]),
    ];
    for (dispersion, fast) in cases {
        assert_as_in_ngspice(strip(StripLaw::Hammerstad, dispersion).at(20e9), fast, 5e-4);
    }
}

/// E. Yamashita, K. Atsuki and T. Ueda, IEEE Transactions MTT-27, 1979, worked out
/// from the values at rest.
#[test]
fn yamashita_counts_as_published() {
    let strip = strip(StripLaw::Hammerstad, Dispersion::Yamashita);
    let rest = strip.at(0.0).effective;
    let bracket = 0.5 + (1.0 + 2.0 * 2.2_f64.log10()).powi(2);
    let f = 4.0 * 0.5e-3 * 20e9 * 8.8_f64.sqrt() / LIGHT_SPEED * bracket;
    let root = rest.sqrt() + (9.8_f64.sqrt() - rest.sqrt()) / (1.0 + 4.0 * f.powf(-1.5));
    assert_near(strip.at(20e9).effective, root * root, 1e-9);
}

/// The attenuation of ngspice 47 at 10 GHz.
#[test]
fn losses_are_those_of_ngspice() {
    let wave = strip(StripLaw::Hammerstad, Dispersion::Kirschning).wave(10e9);
    assert_near(wave.loss / 1e-3, 1.38496, 1e-3);
    let ideal = Substrate { thickness: 0.0, loss_tangent: 0.0, ..ALUMINA };
    let strip = Microstrip::new((StripLaw::Wheeler, Dispersion::Kirschning), ideal, [1e-3, 1.0]);
    assert!(strip.wave(10e9).loss.abs() < f64::MIN_POSITIVE);
}

#[test]
fn pairs_at_rest_are_those_of_ngspice() {
    let [even, odd] = coupled(CoupledLaw::Kirschning, PairDispersion::None).rest;
    assert_as_in_ngspice(even, [62.0846, 7.1107], 5e-4);
    assert_as_in_ngspice(odd, [33.5643, 5.65588], 5e-4);
    // Two papers, one pair of strips. ngspice has 54.33 and 40.20 ohms here.
    let [other_even, other_odd] = coupled(CoupledLaw::Hammerstad, PairDispersion::None).rest;
    assert_near(other_even.impedance, even.impedance, 2e-3);
    assert_near(other_odd.impedance, odd.impedance, 4e-3);
    assert_near(other_odd.effective, 5.64374, 5e-4);
}

#[test]
fn pairs_change_with_the_frequency() {
    let [even, odd] = coupled(CoupledLaw::Kirschning, PairDispersion::Getsinger).at(20e9);
    assert_as_in_ngspice(even, [65.6494, 8.98647], 1e-3);
    assert_as_in_ngspice(odd, [33.6241, 7.32613], 1e-3);

    // Far apart, each of two strips is one alone, and both waves are the same.
    let substrate = Substrate { height: 1e-3, thickness: 0.0, ..ALUMINA };
    let far = Pair::new(
        (CoupledLaw::Kirschning, PairDispersion::Kirschning),
        substrate,
        [1e-3, 30e-3, 1e-3],
    );
    let alone =
        Microstrip::new((StripLaw::Hammerstad, Dispersion::Kirschning), substrate, [1e-3, 1e-3]);
    for frequency in [1e9, 10e9] {
        for wave in far.at(frequency) {
            assert_near(wave.impedance, alone.at(frequency).impedance, 1e-2);
            assert_near(wave.effective, alone.at(frequency).effective, 1e-2);
        }
    }
}

/// Capacitances of ngspice 47, in farads.
#[test]
fn open_ends_are_those_of_ngspice() {
    let cases =
        [(OpenEnd::Kirschning, [48.5093, 48.8982]), (OpenEnd::Hammerstad, [47.7030, 48.5854])];
    let substrate = Substrate { thickness: 10e-6, ..ALUMINA };
    for (law, expected) in cases {
        let strip =
            Microstrip::new((StripLaw::Hammerstad, Dispersion::Kirschning), substrate, [1e-3, 1.0]);
        let mut layout = ohmic_device::CircuitLayout::new();
        let end =
            End::new(&mut layout, "a1".into(), [ohmic_base::Unknown::GROUND; 2], (strip, law));
        for (frequency, expected) in [1e6, 20e9].into_iter().zip(expected) {
            assert_near(end.capacitance(frequency) * 1e15, expected, 1e-3);
        }
    }
}

/// Over all sizes that the papers cover, each formula gives a wave that can exist.
#[test]
fn waves_exist_at_every_size() {
    let sizes = [0.1, 0.5, 1.0, 3.0, 10.0];
    for (u, er) in sizes.into_iter().flat_map(|u| [1.0, 2.2, 9.8, 18.0].map(|er| (u, er))) {
        let substrate = Substrate { permittivity: er, height: 1e-3, thickness: 0.0, ..ALUMINA };
        for frequency in [0.0, 1.0, 1e9, 25e9] {
            for law in [StripLaw::Hammerstad, StripLaw::Wheeler, StripLaw::Schneider] {
                for dispersion in Dispersion::ALL {
                    let strip = Microstrip::new((law, dispersion), substrate, [u * 1e-3, 1.0]);
                    let wave = strip.at(frequency);
                    assert!(
                        wave.is_real(),
                        "{law:?} {dispersion:?} {u} {er} {frequency}: {wave:?}"
                    );
                }
            }
            for (law, dispersion) in [
                (CoupledLaw::Kirschning, PairDispersion::Kirschning),
                (CoupledLaw::Hammerstad, PairDispersion::Getsinger),
            ] {
                let pair = Pair::new((law, dispersion), substrate, [u * 1e-3, 0.5e-3, 1.0]);
                let waves = pair.at(frequency);
                assert!(
                    waves.iter().all(Static::is_real),
                    "{law:?} {u} {er} {frequency}: {waves:?}"
                );
            }
        }
    }
}
