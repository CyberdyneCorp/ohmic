//! Turns noise densities at given frequencies into the terms of the engine.
//!
//! Version 0.3 of the interface only offers the density at one frequency at a
//! time. `white_noise` and `flicker_noise` give `k / f^e`, which two values
//! determine. A third one shows whether the source really has this form.

/// Frequencies in hertz at which a source is sampled.
pub(crate) const FREQUENCIES: [f64; 3] = [1.0, 1e3, 1e6];
/// Largest relative distance from the assumed form, well above rounding errors.
const TOLERANCE: f64 = 1e-9;

/// `(white, flicker, exponent)` of a source with these densities at
/// [`FREQUENCIES`], or `None` when it has another form.
pub(crate) fn fit(densities: [f64; 3]) -> Option<(f64, f64, f64)> {
    // As in ngspice, only the size of a density counts.
    let [first, middle, last] = densities.map(f64::abs);
    if first == middle && middle == last {
        return first.is_finite().then_some((first, 0.0, 1.0));
    }
    let exponent = (first / middle).log10() / 3.0;
    let expected = first * 10_f64.powf(-6.0 * exponent);
    let fits = (last - expected).abs() <= TOLERANCE * last;
    (fits && exponent.is_finite()).then_some((0.0, first, exponent))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_and_flicker_sources() {
        assert_eq!(fit([2e-20; 3]), Some((2e-20, 0.0, 1.0)));
        assert_eq!(fit([0.0; 3]), Some((0.0, 0.0, 1.0)));
        for exponent in [0.8, 1.0, 1.2, 2.0] {
            let (white, flicker, fitted) =
                fit(FREQUENCIES.map(|f| 3e-18 / f.powf(exponent))).unwrap();
            assert_eq!((white, flicker), (0.0, 3e-18));
            assert!((fitted - exponent).abs() < 1e-12, "{fitted}");
        }
    }

    #[test]
    fn other_forms_are_refused() {
        assert_eq!(fit(FREQUENCIES.map(|f| 1e-20 + 1e-18 / f)), None);
        assert_eq!(fit([0.0, 1.0, 1.0]), None);
        assert_eq!(fit([1.0, 1.0, 0.0]), None);
        assert_eq!(fit([f64::NAN; 3]), None);
        assert_eq!(fit([f64::INFINITY; 3]), None);
    }
}
