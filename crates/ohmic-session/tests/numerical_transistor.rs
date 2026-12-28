//! Bipolar transistors that are simulated from their doping. Reference values come from
//! ngspice 47, built with CIDER.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::time::{Duration, Instant};

use ohmic_base::CancelToken;
use ohmic_results::Table;
use ohmic_session::{AnalysisOutcome, BatchSettings, Session};

/// Two transistors that mirror each other.
const MODELS: &str = ".model npn nbjt level=1
+ options defa=1p base.length=1 base.depth=1.25
+ x.mesh node=1 loc=0
+ x.mesh node=61 loc=3
+ domain num=1 material=1
+ material num=1 silicon
+ doping unif n.type conc=1.1e17 x.l=0 x.h=1.02
+ doping unif p.type conc=1.1e16 x.l=0 x.h=1.52
+ doping unif n.type conc=1e15 x.l=0 x.h=3
+ models srh auger conctau concmob fieldmob
+ method ac=direct
.model pnp nbjt level=1
+ options defa=1p base.length=1 base.depth=1.25
+ x.mesh node=1 loc=0
+ x.mesh node=61 loc=3
+ domain num=1 material=1
+ material num=1 silicon
+ doping unif p.type conc=1.1e17 x.l=0 x.h=1.02
+ doping unif n.type conc=1.1e16 x.l=0 x.h=1.52
+ doping unif p.type conc=1e15 x.l=0 x.h=3
+ models srh auger conctau concmob fieldmob
+ method ac=direct
";

fn run(circuit: &str) -> AnalysisOutcome {
    let deck = format!("test\n{circuit}\n{MODELS}.end\n");
    let (session, loaded) = Session::parse("deck.cir".into(), deck, &[]);
    let session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    let outcome = points.remove(0).analyses.remove(0);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    outcome
}

fn table(circuit: &str) -> Table {
    run(circuit).tables.remove(0)
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let at = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[at.unwrap_or_else(|| panic!("no {name} in {:?}", table.info.variables))]
}

#[track_caller]
fn close(value: f64, expected: f64, tolerance: f64) {
    let error = value / expected - 1.0;
    assert!(error.abs() < tolerance, "{value:e} is not {expected:e}: {error:.1e}");
}

/// When a signal passes a level, by its direction.
fn crossings(table: &Table, name: &str, level: f64, is_rising: bool) -> Vec<f64> {
    let (times, values) = (column(table, "time"), column(table, name));
    let steps = times.windows(2).zip(values.windows(2));
    let passes = steps.filter(|(_, y)| {
        if is_rising { y[0] < level && y[1] >= level } else { y[0] >= level && y[1] < level }
    });
    passes.map(|(t, y)| t[0] + (level - y[0]) / (y[1] - y[0]) * (t[1] - t[0])).collect()
}

const BOTH: &str = "VC c 0 3
VB b 0 0.75
Q1 c b 0 npn area=100
VC2 d 0 -3
VB2 g 0 -0.75
Q2 d g 0 pnp area=100";

#[test]
fn both_kinds_have_the_currents_of_ngspice() {
    for (temperature, expected) in [
        (27, [-1.856_729_750e-3, -5.473_398_761e-5, 8.400_818_826e-4, 1.013_298_920e-4]),
        (85, [-5.599_260_729e-3, -6.059_074_078e-4, 2.659_491_187e-3, 1.477_449_188e-3]),
    ] {
        let found = table(&format!("{BOTH}\n.temp {temperature}\n.op"));
        for (name, expected) in ["i(vc)", "i(vb)", "i(vc2)", "i(vb2)"].iter().zip(expected) {
            close(column(&found, name)[0], expected, 5e-4);
        }
    }
}

#[test]
fn the_currents_follow_the_base_voltage_as_in_ngspice() {
    let found = table("VC c 0 3\nVB b 0 0\nQ1 c b 0 npn area=100\n.dc vb 0.45 1.2 0.15");
    let expected = [
        [-1.699_162_260e-7, -8.924_764_139e-10],
        [-3.605_734_435e-5, -2.903_687_541e-7],
        [-1.856_729_748e-3, -5.473_398_755e-5],
        [-7.531_189_597e-3, -1.557_471_557e-3],
        [-2.436_424_163e-2, -1.398_432_110e-2],
        [-9.047_579_786e-2, -7.527_166_790e-2],
    ];
    for (at, [collector, base]) in expected.into_iter().enumerate() {
        close(column(&found, "i(vc)")[at], collector, 1e-3);
        close(column(&found, "i(vb)")[at], base, 4e-3);
    }
}

#[test]
fn an_amplifier_loses_its_gain_as_in_ngspice() {
    let found = table(
        "VC a 0 5\nRC a c 2k\nVB b 0 0.7 ac 1\nRB b x 1k\nQ1 c x 0 npn area=100
.ac dec 1 1meg 10g",
    );
    let expected: [(f64, f64); 5] = [
        (-20.491_755_76, 0.079_596_367),
        (-20.461_515_36, 0.794_800_070),
        (-17.827_480_48, 6.934_500_055),
        (-1.089_289_662, 5.125_502_639),
        (0.359_679_838, 0.411_564_418),
    ];
    // Real and imaginary parts alternate.
    for (found, (real, imaginary)) in column(&found, "v(c)").chunks(2).zip(expected) {
        let error = (found[0] - real).hypot(found[1] - imaginary) / real.hypot(imaginary);
        assert!(error < 5e-4, "{found:?}: {error:e}");
    }
}

#[test]
fn two_inverters_switch_when_those_of_ngspice_do() {
    let found = table(
        "VC a 0 5\nR1 a c 2k\nV1 in 0 0 pulse(0 3 1n 0.1n 0.1n 20n 60n)\nRB in b 10k
Q1 c b 0 npn area=100\nR2 a d 2k\nRB2 c e 10k\nQ2 d e 0 npn area=100
.options reltol=1e-4\n.tran 0.1n 60n",
    );
    for (name, is_rising, expected) in [
        ("v(c)", false, 1.420_85e-9),
        ("v(c)", true, 22.973_4e-9),
        ("v(d)", true, 5.642_92e-9),
        ("v(d)", false, 22.885_3e-9),
    ] {
        let times = crossings(&found, name, 2.5, is_rising);
        let distance = times.iter().map(|time| (time - expected).abs()).fold(1.0, f64::min);
        assert!(distance < 1e-11, "{name} at {expected:e}: {times:?}");
    }
}

/// A transistor that is off has an empty base. With the trapezoidal rule inside the device it
/// rang there and never came back, and the oscillator stood still.
#[test]
fn a_multivibrator_has_the_period_of_ngspice() {
    let found = table(
        "VC a 0 5\nR1 a c 2k\nR2 a d 2k\nRB1 a e 60k\nRB2 a b 60k\nC1 c e 20p\nC2 d b 20p
Q1 c b 0 npn area=100\nQ2 d e 0 npn area=100
.ic v(c)=5 v(d)=0.2 v(b)=-3 v(e)=0.7\n.tran 10n 8u uic",
    );
    let rises = crossings(&found, "v(c)", 2.5, true);
    assert!(rises.len() >= 5, "{rises:?}");
    let periods = (rises.len() - 2) as f64;
    close((rises[rises.len() - 1] - rises[1]) / periods, 1.266_95e-6, 2e-3);
}

#[test]
fn area_multiplier_and_off_do_what_they_say() {
    let found = table(
        "VC c 0 3\nVB b 0 0.7\nVC2 d 0 3\nVC3 e 0 3\nQ1 c b 0 npn area=100
Q2 d b 0 npn area=50 m=2\nQ3 e b 0 npn area=100 off\n.op",
    );
    let one = column(&found, "i(vc)")[0];
    assert!(one < -1e-5, "{one}");
    close(column(&found, "i(vc2)")[0], one, 1e-9);
    close(column(&found, "i(vc3)")[0], one, 1e-6);
}

/// Under `uic` the charges inside belong to the voltages of `ic`, which are base and collector.
#[test]
fn a_transient_analysis_starts_at_the_initial_voltages() {
    let found = table(
        "VC a 0 5\nR1 a c 2k\nRB b 0 10k\nQ1 c b 0 npn area=100 ic=0.7,2
VD d 0 -5\nR2 d e 2k\nRB2 f 0 10k\nQ2 e f 0 pnp area=100 icvbe=-0.7 icvce=-2
.tran 1f 10f uic",
    );
    for (name, expected) in [("v(c)", 2.0), ("v(b)", 0.7), ("v(e)", -2.0), ("v(f)", -0.7)] {
        close(column(&found, name)[0], expected, 2e-2);
    }
}

/// Such a transistor has two states at many voltages, since the collector may empty the base.
/// The one with a filled base makes the circuit easy, and it is the one ngspice finds.
#[test]
fn a_forward_base_is_filled_before_the_collector_can_empty_it() {
    let found = table(
        "VC v 0 5\nR0 a e 3.603k\nR0b a v 2.27k\nR1 b 0 97.7k\nR1b b v 4.84k\nR2 c b 11.8k
R2b c 0 24.9k\nR3 d e 7.46k\nR3b d v 8.3k\nR4b e 0 27.6k\nQ0 0 c a pnp area=10
Q1 0 e c npn area=10\n.op",
    );
    for (name, expected) in
        [("v(a)", 3.583_398_178), ("v(c)", 2.720_234_079), ("v(e)", 3.126_293_835)]
    {
        close(column(&found, name)[0], expected, 1e-4);
    }
}

/// This took minutes, since each iteration began at equilibrium and most led nowhere.
#[test]
fn hard_circuits_end_soon() {
    let start = Instant::now();
    let found = table(
        "VC v 0 12\nR0 a d 7.24k\nR0b a v 180k\nR1 b e 307\nR1b b 0 20.7k\nR2 c 0 1.448k
R3 d b 614\nR3b d 0 3.7k\nR4 e c 10.5k\nR4b e 0 73.5k\nQ0 b c e pnp area=10
Q1 0 e v pnp area=100\n.op",
    );
    for (name, expected) in [("v(c)", 9.959_842_919), ("v(e)", 11.017_430_24)] {
        close(column(&found, name)[0], expected, 1e-4);
    }
    assert!(start.elapsed() < Duration::from_secs(60), "{:?}", start.elapsed());
}

/// The collector voltage empties this base, so the transistor conducts at 0 V. A forward voltage
/// fills the base again within picoseconds. With time steps of 50 ps it once stayed empty forever,
/// and the base took no current from 3 V.
#[test]
fn a_forward_voltage_fills_an_empty_base_in_time() {
    let found = table(
        "VC a 0 5\nRC a c 5k\nVB i 0 pulse(0 3 1n 0.1n 0.1n 10n 100n)\nRB i b 1k
Q1 c b 0 thin area=100\n.temp -20
.model thin nbjt level=1
+ options defa=1p base.length=0.232 base.area=0.16
+ x.mesh n=1 loc=0
+ x.mesh loc=0.5 n=51
+ x.mesh loc=0.84 n=85
+ x.mesh loc=3.61 n=223
+ domain num=1 material=1
+ material num=1 silicon tn=3.9e-9 tp=1e-6
+ doping unif n.type conc=7.29e18 x.l=0 x.h=0.5037
+ doping unif p.type conc=1.584e16 x.l=0 x.h=0.8437
+ doping unif n.type conc=4.918e15 x.l=0 x.h=3.61
+ doping gauss n.type conc=1e19 x.l=3.61 x.h=3.61 char.len=0.1
+ mobility material=1 concmod=ar fieldmod=ar
+ models auger bgn concmob fieldmob srh
.options reltol=1e-4\n.tran 0.05n 10n",
    );
    let (base, collector) = (column(&found, "v(b)"), column(&found, "v(c)"));
    assert!(collector[0] < 2.0, "it is not empty: {}", collector[0]);
    close(base[base.len() - 1], 0.955_62, 2e-3);
    close(collector[collector.len() - 1], 0.015_373, 1e-2);
}

/// The base contact lies where the collector junction has taken all holes away, at 0.82 um of a
/// base that ends at 0.846 um. The rest of the base hung on less current than rounding makes.
#[test]
fn a_base_contact_without_carriers_has_an_operating_point() {
    let found = table(
        "VC c 0 -4.08\nVB b 0 -0.234\nQ1 c b 0 edge area=100\n.temp -20
.model edge nbjt level=1
+ options defa=1p base.depth=0.82 base.length=0.471 base.area=0.81
+ x.mesh n=1 loc=0
+ x.mesh loc=0.61 n=62
+ x.mesh loc=1.03 n=104
+ x.mesh loc=1.77 n=141
+ domain num=1 material=1
+ material num=1 silicon tn=2.07e-7 tp=5.45e-6
+ doping gauss p.type conc=1.546e19 x.l=0 x.h=0 char.len=0.203
+ doping gauss n.type conc=7.392e17 x.l=0 x.h=0 char.len=0.343
+ doping unif p.type conc=1.677e15 x.l=0 x.h=1.77
+ mobility material=1 concmod=ar fieldmod=ar
+ models srh auger bgn conctau concmob fieldmob\n.op",
    );
    // It is off.
    for name in ["i(vc)", "i(vb)"] {
        assert!(column(&found, name)[0].abs() < 2e-11, "{name}: {:e}", column(&found, name)[0]);
    }
}
