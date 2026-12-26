use super::*;
use ohmic_base::Unknown;

fn tone(frequency: f64, harmonics: u32) -> Tone {
    Tone { frequency, harmonics }
}

#[test]
fn products_go_up_in_frequency_and_appear_once() {
    let grid = Grid::new(&[tone(100.0, 2), tone(130.0, 2)], 2, None, 0.0).unwrap();
    let expected = [[0, 0], [-1, 1], [1, 0], [0, 1], [2, 0], [1, 1], [0, 2]];
    assert_eq!(grid.products(), expected);
    let frequencies: Vec<f64> = expected.iter().map(|&product| grid.frequency(product)).collect();
    assert_eq!(frequencies, [0.0, 30.0, 100.0, 130.0, 200.0, 230.0, 260.0]);

    let grid = Grid::new(&[tone(5.0, 3)], 0, Some(4), 0.0).unwrap();
    assert_eq!(grid.products(), [[0, 0], [1, 0], [2, 0], [3, 0]]);
    // Fewer than seven times could not tell three harmonics apart.
    assert_eq!(grid.len(), 7);
}

#[test]
fn a_signal_of_kept_products_survives_both_ways() {
    let tones = [tone(1e6, 3), tone(1.37e6, 2)];
    for (tones, start) in [(&tones[..], 3e-6), (&tones[..1], 0.0), (&tones[..], 7.123e-4)] {
        let grid = Grid::new(tones, 4, None, start).unwrap();
        let count = grid.products().len();
        let amplitudes: Vec<Complex64> = (0..count)
            .map(|k| Complex64::new(1.0 / (k + 1) as f64, if k == 0 { 0.0 } else { k as f64 }))
            .collect();
        // Each tone has a time of its own, so the phase is a sum over tones.
        let instants = grid.instants();
        let signal = |instant: &Instant| -> f64 {
            let terms = grid.products().iter().zip(&amplitudes).map(|(product, amplitude)| {
                let turns: f64 = tones
                    .iter()
                    .zip(product.iter().zip(instant))
                    .map(|(tone, (&k, time))| f64::from(k) * tone.frequency * time)
                    .sum();
                (amplitude * Complex64::cis(TAU * turns.fract())).re
            });
            terms.sum()
        };
        let values = grid.synthesise(&amplitudes);
        for (value, instant) in values.iter().zip(&instants) {
            assert!((value - signal(instant)).abs() < 1e-9, "{value} at {instant:?}");
        }
        let found = grid.analyse(|at| values[at]);
        for (found, expected) in found.iter().zip(&amplitudes) {
            assert!((found - expected).norm() < 1e-11, "{found} is not {expected}");
        }
    }
}

#[test]
fn tones_whose_products_coincide_are_refused() {
    let tones = [tone(1e3, 3), tone(2e3, 3)];
    let message = Grid::new(&tones, 3, None, 0.0).unwrap_err().to_string();
    assert!(message.contains("same frequency"), "{message}");
    // With products of first order only, nothing coincides.
    assert!(Grid::new(&tones, 1, None, 0.0).is_ok());
    for bad in [&[][..], &[tone(0.0, 1)], &[tone(1.0, 0)], &[tone(1.0, 1); 3]] {
        assert!(Grid::new(bad, 1, None, 0.0).is_err());
    }
}

#[test]
fn aligning_moves_every_harmonic_by_the_same_time() {
    let row = |value: Complex64| vec![Complex64::ZERO, value];
    let mut spectrum = Spectrum {
        products: vec![[0, 0], [1, 0], [2, 0]],
        frequencies: vec![0.0, 1.0, 2.0],
        amplitudes: vec![
            row(Complex64::new(4.0, 0.0)),
            row(Complex64::from_polar(3.0, 0.5)),
            row(Complex64::from_polar(2.0, 1.2)),
        ],
    };
    spectrum.align(Probe::Voltage([Unknown(1), Unknown::GROUND]));
    let expected = [(4.0, 0.0), (3.0, 0.0), (2.0, 0.2)];
    for (row, (size, angle)) in spectrum.amplitudes.iter().zip(expected) {
        assert!((row[1] - Complex64::from_polar(size, angle)).norm() < 1e-14, "{row:?}");
    }
}
