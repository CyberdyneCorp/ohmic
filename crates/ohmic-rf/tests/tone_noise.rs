//! Tests of `.pnoise` with two tones against formulas, against `.noise`, and
//! against `.pnoise` with one tone, which finds its steady state by shooting and
//! works by time.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::{CancelToken, SimResult, SimWarning};
use ohmic_results::{MemorySink, Observer, Run, Table};

const BOLTZMANN: f64 = 1.380_649e-23;
/// The temperature of `.options temp=27`.
const KELVIN: f64 = 300.15;

#[derive(Default)]
struct Notes(Vec<SimWarning>);

impl Observer for Notes {
    fn warning(&mut self, warning: &SimWarning) {
        self.0.push(warning.clone());
    }
}

fn run(netlist: &str) -> SimResult<(Vec<Table>, Vec<SimWarning>)> {
    let text = format!("test\n{netlist}\n.end\n");
    let loaded = ohmic_circuit::load("test.cir".into(), text, &[]);
    let Some(mut deck) = loaded.deck else { panic!("{:?}", loaded.diagnostics) };
    let (cancel, mut sink, mut notes) =
        (CancelToken::default(), MemorySink::default(), Notes::default());
    let mut run = Run { sink: &mut sink, observer: &mut notes, cancel: &cancel };
    for spec in &deck.analyses {
        if ohmic_rf::handles(spec) {
            ohmic_rf::run(&deck.circuit, spec, &mut run)?;
        } else {
            ohmic_engine::run(&mut deck.circuit, spec, &mut run)?;
        }
    }
    Ok((sink.into_tables(), notes.0))
}

fn tables(netlist: &str) -> Vec<Table> {
    run(netlist).unwrap().0
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let at = table.info.variables.iter().position(|variable| variable.name == name).unwrap();
    &table.columns[at]
}

#[track_caller]
fn close(value: f64, expected: f64, relative: f64) {
    let error = (value / expected - 1.0).abs();
    assert!(error < relative, "{value:e} instead of {expected:e}, off by {error:e}");
}

/// The noise density of a resistor.
fn thermal(ohms: f64) -> f64 {
    4.0 * BOLTZMANN * KELVIN * ohms
}

const TONES: &str = "V2 x 0 sin(0 2 1meg)\nV3 y 0 sin(0 3 1.3meg)\n";

/// `a(t) = 2 sin(w1 t) 3 sin(w2 t)` has four products of the amplitude 6/4, from
/// each of which comes white noise. The input only counts at one of them.
#[test]
fn a_multiplier_folds_noise_over_the_products_of_both_tones() {
    let table = tables(&format!(
        "V1 in 0 0\nR1 in a 1k\n{TONES}B1 0 out i=1m*v(a)*v(x)*v(y)\nR2 out 0 1k\n\
         .pnoise v(out) V1 dec 2 100 1k fund=1meg f2=1.3meg harmonics=2 input=-1 input2=1"
    ))
    .remove(0);
    for row in 0..3 {
        close(column(&table, "onoise_r1")[row].powi(2), 4.0 * 2.25 * thermal(1e3), 1e-9);
        close(column(&table, "onoise_r2")[row].powi(2), thermal(1e3), 1e-9);
        let total = (4.0 * 2.25 + 1.0) * thermal(1e3);
        close(column(&table, "inoise_spectrum")[row].powi(2), total / 2.25, 1e-9);
    }
}

/// `(2 sin(w1 t) + 3 sin(w2 t)) v` brings noise from beside each tone. The
/// output lies beside `f2 - f1`, so that the input at `f2` comes over `f1`.
#[test]
fn the_output_may_lie_beside_a_product() {
    let table = tables(&format!(
        "V1 in 0 0\nR1 in a 1k\n{TONES}B1 0 out i=1m*v(a)*(v(x)+v(y))\nR2 out 0 1k\n\
         .pnoise v(out) V1 lin 1 10 10 fund=1meg f2=1.3meg harmonics=3\n\
         + harmonic=-1 harmonic2=1 input2=1"
    ))
    .remove(0);
    let expected = 2.0 * (1.0 + 2.25) * thermal(1e3);
    close(column(&table, "onoise_r1")[0].powi(2), expected, 1e-9);
    let total = expected + thermal(1e3);
    close(column(&table, "inoise_spectrum")[0].powi(2), total / 1.0, 1e-9);
}

/// Flicker noise is different at each frequency that it comes from. The diode
/// rests, so that `.noise` knows its density there.
#[test]
fn flicker_noise_is_folded_with_its_density_at_each_product() {
    let diode = "I1 0 a 1m\nD1 a 0 dm\n.model dm d(is=1e-14 kf=1e-9)\nR1 a 0 100k\n";
    let folded = tables(&format!(
        "{diode}{TONES}B1 0 out i=1m*v(a)*v(x)*v(y)\nR2 out 0 1k\n\
         .pnoise v(out) lin 1 20k 20k fund=1meg f2=1.3meg harmonics=2"
    ))
    .remove(0);
    let sidebands = [2.32e6, 2.28e6, 0.32e6, 0.28e6];
    let sum: f64 = sidebands
        .iter()
        .map(|f| {
            let plain = tables(&format!("{diode}V1 b 0 0\nR9 b 0 1\n.noise v(a) V1 lin 1 {f} {f}"));
            2.25 * column(&plain[0], "onoise_spectrum")[0].powi(2)
        })
        .sum();
    let part = |name| column(&folded, name)[0].powi(2);
    close(part("onoise_d1") + part("onoise_r1"), sum, 1e-6);
    // White noise alone would be the same at each.
    let white = tables(&format!(
        "{}{TONES}B1 0 out i=1m*v(a)*v(x)*v(y)\nR2 out 0 1k\n\
         .pnoise v(out) lin 1 20k 20k fund=1meg f2=1.3meg harmonics=2",
        diode.replace("kf=1e-9", "")
    ))
    .remove(0);
    assert!(column(&white, "onoise_d1")[0].powi(2) < 0.5 * sum);
}

/// Two sines too small to move the bias leave the noise of `.noise`, also where
/// it appears at two places of a transistor (`tnoimod=2`).
#[test]
fn a_circuit_that_does_not_change_has_the_noise_of_an_operating_point() {
    let tables = tables(
        "Vin in 0 dc 0.6 sin(0.6 1n 1k)\nVcc vcc 0 dc 1.2 sin(1.2 1n 1.3k)\nR1 in b 1k\n\
         M1 c b 0 0 mn w=10u l=1u\nRc vcc c 2k\nC1 c 0 1p\n\
         .model mn nmos level=14 version=4.8 tnoimod=2 fnoimod=1 toxe=2.2n vth0=0.3 ndep=1.8e18\n\
         .noise v(c) Vin dec 1 10 10g\n\
         .pnoise v(c) Vin dec 1 10 10g fund=1k f2=1.3k harmonics=1",
    );
    let names: Vec<&str> = tables.iter().map(|table| table.info.analysis).collect();
    assert_eq!(names, ["noise", "integrated noise", "pnoise", "pnoiseinfo"]);
    for name in ["frequency", "onoise_spectrum", "inoise_spectrum"] {
        let pairs = column(&tables[2], name).iter().zip(column(&tables[0], name));
        pairs.for_each(|(value, expected)| close(*value, *expected, 1e-6));
    }
    assert_eq!(column(&tables[3], "frequency"), [1e3]);
    assert_eq!(column(&tables[3], "frequency2"), [1.3e3]);
}

fn mixer(blocker: &str) -> String {
    format!(
        "V1 rf 0 {blocker}\nR1 rf a 50\nVlo lo 0 sin(0.3 0.7 1meg)\nRlo lo b 50\nD1 a c dm\n\
         D2 b c dm\nRo c 0 200\nCo c 0 100p\n\
         .model dm d(is=1e-12 n=1.05 rs=5 cjo=2p tt=0.1n kf=1e-14 af=1)\n"
    )
}

/// Both tones are multiples of 100 kHz, so that one tone at that frequency finds
/// the same noise by shooting and integration over time.
#[test]
fn a_mixer_with_a_blocker_agrees_with_a_common_period() {
    let circuit = mixer("sin(0 0.5 1.3meg)");
    let tables = tables(&format!(
        "{circuit}.pnoise v(c) V1 dec 1 10k 40k fund=1meg f2=1.3meg harmonics=8 harmonics2=5 \
         input2=1\n\
         .pnoise v(c) V1 dec 1 10k 40k fund=100k input=13 points=1000"
    ));
    let (two, one) = (&tables[0], &tables[2]);
    let pair = |name: &str| (column(two, name)[0], column(one, name)[0]);
    for (name, allowed) in [
        ("onoise_spectrum", 2e-3),
        ("onoise_d1", 5e-3),
        ("onoise_d2", 5e-3),
        ("inoise_spectrum", 0.02),
    ] {
        let (value, expected) = pair(name);
        close(value, expected, allowed);
    }
    // The estimate is of the size of the error.
    let error = column(&tables[1], "error")[0];
    assert!((2e-4..1e-2).contains(&error), "{error}");
}

#[test]
fn a_small_second_tone_changes_nothing() {
    let small = mixer("sin(0 1u 1.3meg)");
    let two = tables(&format!(
        "{small}.pnoise v(c) V1 lin 2 10k 20k fund=1meg f2=1.3meg harmonics=12 harmonics2=1 \
         order=13 input=1"
    ));
    let one = tables(&format!("{}.pnoise v(c) V1 lin 2 10k 20k fund=1meg input=1", mixer("0")));
    for name in ["onoise_spectrum", "inoise_spectrum"] {
        for row in 0..2 {
            close(column(&two[0], name)[row], column(&one[0], name)[row], 1e-3);
        }
    }
}

#[test]
fn the_number_of_threads_changes_nothing() {
    let deck = format!(
        "{}.pnoise v(c) V1 dec 3 10k 100k fund=1meg f2=1.3meg harmonics=3",
        mixer("sin(0 0.2 1.3meg)")
    );
    let with = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
        pool.install(|| tables(&deck))
    };
    assert_eq!(with(1), with(4));
}

#[test]
fn too_few_harmonics_are_reported() {
    let warned = |harmonics: u32| {
        let deck = format!(
            "{}.pnoise v(c) lin 1 10k 10k fund=1meg f2=1.3meg harmonics={harmonics}",
            mixer("sin(0 0.5 1.3meg)")
        );
        run(&deck).unwrap().1.iter().any(|warning| {
            matches!(warning, SimWarning::Balance { unknown, .. } if unknown == "onoise_spectrum")
        })
    };
    assert!(warned(1));
    assert!(!warned(8));
}

#[test]
fn circuits_that_noise_does_not_cover_are_refused() {
    let line = format!(
        "{TONES}T1 x 0 out 0 z0=50 td=1n\nR1 out y 50\n\
         .pnoise v(out) lin 1 1k 1k fund=1meg f2=1.3meg harmonics=2"
    );
    let error = run(&line).unwrap_err().to_string();
    assert!(error.contains("do not support transmission lines"), "{error}");
}
