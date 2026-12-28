//! Compares measurements with ngspice 47 on the very same samples.
//!
//! `testdata/measure.cir` is the deck that wrote the raw files and printed
//! the numbers below. Run it again with `ngspice -b measure.cir`.

use std::collections::HashMap;

use ohmic_base::{Dialect, SourceId, Span};
use ohmic_results::{Table, read_raw};

use crate::{FourierOptions, code, evaluate, fourier};

const TRAN: &[u8] = include_bytes!("../testdata/tran.raw");
const AC: &[u8] = include_bytes!("../testdata/ac.raw");
const DC: &[u8] = include_bytes!("../testdata/dc.raw");

fn table(raw: &[u8]) -> Table {
    read_raw(raw).unwrap().remove(0).table
}

/// Runs each statement. Its value must be within a relative `tolerance`.
fn compare(raw: &[u8], cases: &[(&str, f64)], tolerance: f64) {
    let table = table(raw);
    for (text, expected) in cases {
        let text = format!("{} m {text}", table.info.analysis);
        let span = Span::new(SourceId(0), 0, 0);
        let (results, diagnostics) =
            evaluate(&[(text.clone(), span)], &table, &HashMap::new(), Dialect::Ngspice);
        // ngspice takes the real part of `v(out)` without a word.
        let is_expected = diagnostics.iter().all(|found| found.code == code::REAL_PART);
        assert!(is_expected, "{text}: {diagnostics:?}");
        let value = *results[0].value.as_ref().unwrap_or_else(|error| panic!("{text}: {error}"));
        let error = (value - expected).abs() / expected.abs().max(f64::MIN_POSITIVE);
        let is_near = value == *expected || error <= tolerance;
        assert!(is_near, "{text}: {value:e}, expected {expected:e}, error {error:e}");
    }
}

#[test]
fn transient_events_and_averages() {
    compare(
        TRAN,
        &[
            ("trig v(in) val=2.5 rise=1 targ v(out) val=1.5 rise=1", 3.941604017192e-06),
            ("trig v(in) val=2.5 fall=1 targ v(out) val=1.5 rise=2", 6.195762132793e-05),
            ("trig at=20u targ v(out) val=1 cross=last", 1.933674725965e-04),
            ("when v(out)=2", 1.714858801518e-05),
            ("when v(out)=2 fall=last", 1.563759383653e-04),
            ("when v(out)=2 cross=3", 1.171747584097e-04),
            ("find v(in) at=11u", 2.5),
            ("find v(in) when v(out)=1 fall=1", 0.0),
            ("deriv v(out) when v(out)=1 rise=1", 3.592042176740e+05),
            ("avg v(out)", 1.334808873793),
            ("min v(out)", 0.0),
            ("max v(out)", 3.328250651788),
            ("pp v(out)", 3.328250651788),
            ("min_at v(out)", 1.0e-05),
            ("max_at v(out)", 1.52e-04),
        ],
        1e-10,
    );
}

#[test]
fn falling_dc_sweep() {
    compare(
        DC,
        &[
            ("find v(out) at=0.6", 0.4),
            ("when v(out)=0.5", 0.75),
            ("when v(out)=0.5 fall=1", 0.75),
            ("avg v(out) from=0 to=1.1", 3.666666666667e-01),
            ("integ v(out) from=0 to=1.1", 4.033333333333e-01),
        ],
        1e-10,
    );
}

#[test]
fn ac_parts() {
    compare(
        AC,
        &[
            ("find vdb(out) at=1k", -3.529034494508),
            ("find vp(out) at=1k", -4.081816471833e-02),
            ("max vm(out)", 6.666611287909e-01),
            ("max_at vm(out)", 100.0),
            ("when vdb(out)=-10 fall=1", 4.612389879759e+04),
            ("find v(out) at=30k", 2.774700983974e-01),
            ("find vi(out) at=30k", -3.220611886706e-01),
            ("avg vm(out) from=1k to=100k", 3.461680177328e-01),
        ],
        1e-10,
    );
}

/// ngspice joins `from` to the second sample inside the window and skips the
/// first (its average here is 2.194514), and uses Simpson's rule for `integ`
/// and `rms` where three samples happen to be equally spaced (1.360276e-4 and
/// 2.515917). The numbers below are exact for straight lines between the
/// samples, from `testdata/exact.py`. With a step of 10 ns, ngspice moves to
/// 2.194418, 1.360539e-4 and 2.509875, nearer to these than to its own.
#[test]
fn windows_are_exact_where_ngspice_is_not() {
    compare(
        TRAN,
        &[
            ("integ v(out)", 0.0002936579522344731),
            ("rms v(out)", 1.9239555841172895),
            ("avg v(out) from=15u to=77u", 2.1949910925121285),
            ("integ v(out) from=15u to=77u", 0.00013608944773575197),
            ("rms v(out) from=15u to=77u", 2.5113290428831236),
        ],
        1e-12,
    );
}

/// Results that differ from ngspice by intention.
#[test]
fn known_differences() {
    compare(
        TRAN,
        &[
            // The output falls through 1 V at 61.03 us, in the first step after
            // `td`. ngspice does not look there and finds the next fall instead.
            (
                "trig v(in) val=1 td=60u rise=1 targ v(out) val=1 td=60u fall=1",
                6.102999976857312e-05 - 110.4e-6,
            ),
            // The maximum is at the edge of the window, between two samples.
            // ngspice only looks at whole samples and says 0.774.
            ("max_at v(out) from=60u to=90u", 60e-6),
        ],
        1e-9,
    );
    // The slope at a finer step is 57033. ngspice takes the parabola through
    // the sample further away, 53263; this takes the nearer one.
    compare(TRAN, &[("deriv v(out) at=25.3u", 58835.87653874825)], 1e-9);
}

/// `fourier 10k v(out)` with `numdgt=16`.
#[test]
fn harmonics() {
    let result = fourier(&table(TRAN), "v(out)", 10e3, &FourierOptions::default()).unwrap();
    let expected = [
        (1.905685659224563, 24.53034072827459),
        (0.3956248288845602, -36.0153363692288),
        (0.3240724517145991, 88.79360262761325),
        (0.2286637889166633, 37.81025587580887),
        (0.0560708997836462, 168.2735493186759),
        (0.1265803764019376, 122.5978306599315),
        (0.01779594790116557, 81.33519368605961),
        (0.06501736969204604, -148.406103535729),
        (0.03717926100298172, 168.8062045173995),
    ];
    assert_eq!(result.harmonics.len(), expected.len());
    for (harmonic, (magnitude, phase)) in result.harmonics.iter().zip(expected) {
        assert!((harmonic.magnitude - magnitude).abs() < 1e-12, "{harmonic:?}");
        assert!((harmonic.phase - phase).abs() < 1e-9, "{harmonic:?}");
    }
    assert!((result.dc - 1.400148417271027).abs() < 1e-12);
    // Printed with six digits only.
    assert!((result.total_harmonic_distortion().unwrap() - 30.5491).abs() < 1e-4);
}
