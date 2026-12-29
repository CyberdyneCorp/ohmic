//! Diodes, bipolar transistors and MOSFETs that are simulated from their doping in two
//! dimensions. Reference values come from ngspice 47, built with CIDER.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::CancelToken;
use ohmic_results::Table;
use ohmic_session::{AnalysisOutcome, BatchSettings, DeviceSetting, Session};

/// A diode with a contact on a part of its surface, a planar transistor and a MOSFET of 1 um.
const MODELS: &str = "\
.model side numd level=2
+ options defw=10u
+ x.mesh loc=0 n=1
+ x.mesh loc=2 n=11
+ y.mesh loc=0 n=1
+ y.mesh loc=0.6 n=13
+ y.mesh loc=2 n=20
+ domain num=1 material=1
+ material num=1 silicon tn=0.1u tp=0.1u
+ electrode num=1 x.h=0.6 y.h=0
+ electrode num=2 y.l=2
+ doping unif n.type conc=1e16
+ doping gauss p.type conc=1e19 x.l=0 x.h=0.7 y.l=0 y.h=0 char.l=0.12 ratio=0.8
+ doping gauss n.type conc=1e19 y.l=2 y.h=2 lat.unif char.l=0.2
+ models srh auger bgn conctau concmob fieldmob
.model flat nbjt level=2
+ options defw=10u
+ x.mesh loc=0 n=1
+ x.mesh loc=3 n=16
+ y.mesh loc=0 n=1
+ y.mesh loc=0.5 n=16
+ y.mesh loc=2 n=26
+ domain num=1 material=1
+ material num=1 silicon tn=0.1u tp=0.1u
+ electrode num=1 y.l=2
+ electrode num=2 x.h=0.6 y.h=0
+ electrode num=3 x.l=1.6 y.h=0
+ doping unif n.type conc=5e15
+ doping gauss p.type conc=3e17 y.l=0 y.h=0 lat.unif char.l=0.2
+ doping gauss p.type conc=1e19 x.l=0 x.h=0.6 y.l=0 y.h=0 char.l=0.08 ratio=0.8
+ doping gauss n.type conc=1e20 x.l=1.6 x.h=3 y.l=0 y.h=0 char.l=0.08 ratio=0.8
+ doping gauss n.type conc=1e19 y.l=2 y.h=2 lat.unif char.l=0.2
+ models srh auger bgn conctau concmob fieldmob
.model gated numos
+ options defw=10u
+ x.mesh loc=0 n=1
+ x.mesh loc=0.8 n=5
+ x.mesh loc=1.2 n=9
+ x.mesh loc=1.8 n=13
+ x.mesh loc=2.2 n=17
+ x.mesh loc=3 n=21
+ y.mesh loc=-0.02 n=1
+ y.mesh loc=0 n=3
+ y.mesh loc=0.01 n=7
+ y.mesh loc=0.1 n=12
+ y.mesh loc=1.5 n=19
+ domain num=1 material=1 y.h=0
+ domain num=2 material=2 y.l=0
+ material num=1 oxide
+ material num=2 silicon tn=0.1u tp=0.1u
+ interface dom=2 nei=1 x.l=1 x.h=2 layer.width=0
+ electrode num=1 x.l=2.4 y.l=0 y.h=0
+ electrode num=2 x.l=0.9 x.h=2.1 y.h=-0.02
+ electrode num=3 x.h=0.6 y.l=0 y.h=0
+ electrode num=4 y.l=1.5
+ contact num=2 workf=4.1
+ doping unif p.type conc=3e16
+ doping gauss n.type conc=1e20 x.l=0 x.h=0.9 y.l=0 y.h=0 char.l=0.08 ratio=0.8
+ doping gauss n.type conc=1e20 x.l=2.1 x.h=3 y.l=0 y.h=0 char.l=0.08 ratio=0.8
+ models srh auger conctau concmob fieldmob surfmob transmob";

fn run(circuit: &str) -> (AnalysisOutcome, Vec<String>) {
    let deck = format!("test\n{circuit}\n{MODELS}\n.end\n");
    let (session, loaded) = Session::parse("deck.cir".into(), deck, &[]);
    let warnings = loaded.diagnostics.iter().map(|found| found.message.clone()).collect();
    let session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    (points.remove(0).analyses.remove(0), warnings)
}

fn table(circuit: &str) -> Table {
    let mut outcome = run(circuit).0;
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    outcome.tables.remove(0)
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

#[track_caller]
fn all_close(found: &[f64], expected: &[f64], tolerance: f64) {
    assert_eq!(found.len(), expected.len());
    found.iter().zip(expected).for_each(|(found, expected)| close(*found, *expected, tolerance));
}

/// Compares complex numbers, whose two parts alternate.
#[track_caller]
fn waves_close(found: &[f64], expected: &[(f64, f64)], tolerance: f64) {
    assert_eq!(found.len(), 2 * expected.len());
    for (found, (real, imaginary)) in found.chunks(2).zip(expected) {
        let error = (found[0] - real).hypot(found[1] - imaginary) / real.hypot(*imaginary);
        assert!(error < tolerance, "{found:?} is not {real} {imaginary}: {error:.1e}");
    }
}

/// The first time at which a signal passes a level in a direction, after some time.
fn crossing(table: &Table, name: &str, level: f64, is_rising: bool) -> f64 {
    let (times, values) = (column(table, "time"), column(table, name));
    let mut steps = times.windows(2).zip(values.windows(2));
    let found = steps.find(|(_, y)| {
        if is_rising { y[0] < level && y[1] >= level } else { y[0] >= level && y[1] < level }
    });
    let (t, y) = found.unwrap_or_else(|| panic!("{name} never passes {level}"));
    t[0] + (level - y[0]) / (y[1] - y[0]) * (t[1] - t[0])
}

#[test]
fn a_transistor_has_the_currents_of_ngspice() {
    let found = table("VC c 0 3\nVB b 0 0\nQ1 c b 0 flat\n.dc vb 0.7 0.9 0.1");
    all_close(
        column(&found, "i(vc)"),
        &[-4.936_312_804e-4, -1.962_085_501e-3, -4.652_926_206e-3],
        3e-4,
    );
    all_close(
        column(&found, "i(vb)"),
        &[-3.454_328_293e-7, -1.039_274_596e-5, -1.283_713_614e-4],
        5e-4,
    );
}

#[test]
fn a_mosfet_has_the_currents_of_ngspice() {
    let found = table("VD d 0 2\nVG g 0 0\nVB b 0 -1\nM1 d g 0 b gated\n.dc vg 1 5 2");
    all_close(
        column(&found, "i(vd)"),
        &[-1.025_441_068e-4, -1.948_399_245e-3, -3.738_883_625e-3],
        2.5e-3,
    );
    let found = table("VD d 0 0\nVG g 0 3\nM1 d g 0 0 gated w=2\n.dc vd 0.5 4.5 2");
    all_close(
        column(&found, "i(vd)"),
        &[-1.856_613_029e-3, -4.547_052_044e-3, -4.952_819_2e-3],
        2e-3,
    );
}

#[test]
fn small_signals_are_those_of_ngspice() {
    let found = table("V1 a 0 0.75 ac 1\nR1 a b 1k\nD1 b 0 side\n.ac dec 1 10meg 1g");
    let expected = [
        (0.819_966_552_15, -0.070_045_493_8),
        (0.483_354_245_18, -0.285_055_136_3),
        (0.235_358_968_07, -0.083_897_508_48),
    ];
    waves_close(column(&found, "v(b)"), &expected, 3e-4);
    let found = table(
        "VC a 0 5\nRC a c 1k\nVB b 0 0.75 ac 1\nRB b x 1k\nQ1 c x 0 flat\n.ac dec 1 10meg 1g",
    );
    let expected = [
        (-10.732_014_06, 0.349_747_652_76),
        (-9.629_388_215, 3.094_166_205_2),
        (-1.798_760_61, 2.876_803_831_8),
    ];
    waves_close(column(&found, "v(c)"), &expected, 3e-4);
    let found = table(
        "VDD a 0 5\nRD a d 2k\nVG g 0 2 ac 1\nRG g x 10k\nM1 d x 0 0 gated\n.ac dec 1 10meg 1g",
    );
    let expected = [
        (-1.894_472_477, 0.035_324_454_862),
        (-1.834_202_62, 0.342_543_107_54),
        (-0.382_493_188, 0.847_514_649_36),
    ];
    waves_close(column(&found, "v(d)"), &expected, 2e-3);
}

/// The quantities at rest are those that differences of the currents give.
#[test]
fn quantities_are_slopes_of_the_currents() {
    let circuit = |gate: f64| {
        format!(
            "VD d 0 2\nVG g 0 {gate}\nM1 d g 0 0 gated\n.op
.save i(vd) @m1[id] @m1[gm] @m1[g12] @m1[vgs] @m1[is]"
        )
    };
    let [low, middle, high] = [1.999, 2.0, 2.001].map(|gate| table(&circuit(gate)));
    let current = |table: &Table| -column(table, "i(vd)")[0];
    let slope = (current(&high) - current(&low)) / 2e-3;
    let quantity = |name: &str| column(&middle, &format!("@m1[{name}]"))[0];
    close(quantity("gm"), slope, 1e-5);
    close(quantity("g12"), slope, 1e-5);
    close(quantity("id"), current(&middle), 1e-6);
    close(quantity("is"), -current(&middle), 1e-6);
    close(quantity("vgs"), 2.0, 1e-12);
}

#[test]
fn sizes_of_an_element_multiply_its_currents() {
    let found = table(
        "V1 a 0 0.7\nV2 b 0 0.7\nV3 c 0 0.7\nD1 a 0 side area=6\nD2 b 0 side w=2 m=3
D3 c 0 side\n.op",
    );
    let current = |name: &str| column(&found, name)[0];
    close(current("i(v1)"), 6.0 * current("i(v3)"), 1e-9);
    close(current("i(v2)"), 6.0 * current("i(v3)"), 1e-9);
}

/// The scale of the lengths of compact MOSFETs is none for the relative width of a mesh.
#[test]
fn a_scale_of_the_circuit_leaves_the_mesh_alone() {
    let current = |options: &str| {
        let circuit = format!("VD d 0 1\nVG g 0 2\nM1 d g 0 0 gated w=2\n{options}\n.op");
        column(&table(&circuit), "i(vd)")[0]
    };
    close(current(".option scale=1u"), current(""), 1e-12);
}

#[test]
fn what_has_no_effect_or_no_value_is_said() {
    let circuit = "VD d 0 1\nVG g 0 2\nM1 d g 0 0 gated";
    let (_, warnings) = run(&format!("{circuit} l=1u off\n.op"));
    let messages = warnings.join("\n");
    assert!(messages.contains("`l` has no effect"), "{messages}");
    assert!(messages.contains("`off` has no effect"), "{messages}");
    let (_, warnings) = run(&format!("{circuit}\n.tran 1p 2p\n.save @m1[gm] @m1[vds] @m1[vgs]"));
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("`gm` of `m1` is only known at rest"), "{warnings:?}");
}

#[test]
fn edges_come_when_those_of_ngspice_do() {
    let options = ".options reltol=1e-4\n.tran 0.05n";
    let diode =
        format!("V1 i 0 pulse(1 -2 1n 0.1n 0.1n 8n 20n)\nR1 i a 1k\nD1 a 0 side\n{options} 9.3n");
    let transistor = format!(
        "VC a 0 5\nRC a c 2k\nVB i 0 pulse(0 2 1n 0.1n 0.1n 4n 20n)\nRB i b 5k
Q1 c b 0 flat\n{options} 7.3n"
    );
    let mosfet = format!(
        "VD a 0 5\nRD a d 5k\nVG g 0 pulse(0 5 1n 0.1n 0.1n 2n 20n)\nM1 d g 0 0 gated
CL d 0 50f\n{options} 3.5n"
    );
    for (circuit, name, level, [falls, rises]) in [
        (diode, "v(a)", 0.0, [1.108_3e-9, 9.170_5e-9]),
        (transistor, "v(c)", 2.5, [1.145_6e-9, 7.126_9e-9]),
        (mosfet, "v(d)", 2.5, [1.100_2e-9, 3.372_7e-9]),
    ] {
        let found = table(&circuit);
        for (is_rising, expected) in [(false, falls), (true, rises)] {
            let time = crossing(&found, name, level, is_rising);
            assert!((time - expected).abs() < 3e-12, "{name} at {expected:e}: {time:e}");
        }
    }
}

#[test]
fn threads_do_not_change_results() {
    let deck = format!(
        "test\nV1 a 0 0.7\nR1 a b 1k\nD1 b 0 side\n.step temp 0 60 20\n.op\n{MODELS}\n.end\n"
    );
    let (session, loaded) = Session::parse("deck.cir".into(), deck, &[]);
    let session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    let voltages = |jobs: usize| {
        let points =
            session.run_all(&BatchSettings { jobs, ..BatchSettings::new(&cancel) }).unwrap();
        let of_point = |point: &ohmic_session::PointOutcome| {
            column(&point.analyses[0].tables[0], "v(b)")[0].to_bits()
        };
        points.iter().map(of_point).collect::<Vec<u64>>()
    };
    let one = voltages(1);
    assert_eq!(one.len(), 4);
    assert_eq!(voltages(4), one);
}

/// The bulk has ten digits less current than source and drain, whose rounding must not reach it.
/// It once followed from the others, and the iteration never came within `abstol`.
#[test]
fn a_small_current_has_no_rounding_of_the_large_ones() {
    let found = table(
        "\
VD d 0 0.1
VG g 0 3
VB b 0 0
M1 d g 0 b quiet
.op
.model quiet numos
+ x.mesh l=0 n=1
+ x.mesh l=0.600 n=4
+ x.mesh l=1.000 n=8
+ x.mesh l=2.510 n=14
+ x.mesh l=2.910 n=18
+ x.mesh l=3.51 n=21
+ y.mesh l=-0.0198 n=1
+ y.mesh l=0 n=3
+ y.mesh l=0.008 n=8
+ y.mesh l=0.08 n=14
+ y.mesh l=1.2 n=21
+ domain num=1 material=1 y.h=0
+ domain num=2 material=2 y.l=0
+ material num=1 oxide
+ material num=2 silicon tn=1e-7 tp=1e-7
+ electrode num=1 x.l=3.010 x.h=3.51 y.l=0 y.h=0
+ electrode num=2 x.l=0.700 x.h=2.810 iy.l=1 iy.h=1
+ electrode num=3 x.l=0 x.h=0.500 y.l=0 y.h=0
+ electrode num=4 y.l=1.2 y.h=1.2
+ contact num=2 workf=4.1
+ doping unif p.type conc=3.864e+16
+ doping gauss n.type conc=1e20 x.l=0 x.h=0.700 y.l=0 y.h=0 char.l=0.113 ratio=0.6
+ doping gauss n.type conc=1e20 x.l=2.810 x.h=3.51 y.l=0 y.h=0 char.l=0.113 ratio=0.8
+ interface dom=2 nei=1 x.l=0.80 x.h=2.71 layer.width=0
+ models bgn srh conctau fieldmob transmob surfmob",
    );
    close(column(&found, "i(vd)")[0], -11.466_524_26, 1e-3);
    close(column(&found, "i(vb)")[0], 3.951_724_281e-10, 2e-3);
}

/// The currents of a transistor that is off once had the rounding errors of its diffusions, a third
/// of their value: with `transmob`, no line around a contact could pass below the gate.
#[test]
fn the_currents_of_a_transistor_that_is_off_have_no_rounding() {
    let found = table(
        "\
.options gmin=1e-20 abstol=1e-13
VD d 0 2
VG g 0 0.7
VB b 0 -1
M1 d g 0 b leaking
.op
.model leaking numos
+ x.mesh l=0 n=1
+ x.mesh l=0.6 n=4
+ x.mesh l=1 n=8
+ x.mesh l=3.05 n=14
+ x.mesh l=3.45 n=18
+ x.mesh l=4.05 n=21
+ y.mesh l=-0.0307 n=1
+ y.mesh l=0 n=3
+ y.mesh l=0.008 n=8
+ y.mesh l=0.08 n=14
+ y.mesh l=1.2 n=21
+ domain num=1 material=1 y.h=0
+ domain num=2 material=2 y.l=0
+ material num=1 oxide
+ material num=2 silicon tn=1e-6 tp=1e-7
+ electrode num=1 x.l=3.55 x.h=4.05 y.l=0 y.h=0
+ electrode num=2 x.l=0.7 x.h=3.35 iy.l=1 iy.h=1
+ electrode num=3 x.l=0 x.h=0.5 y.l=0 y.h=0
+ electrode num=4 y.l=1.2 y.h=1.2
+ contact num=2 workf=4.1
+ doping unif p.type conc=5.224e+16
+ doping gauss n.type conc=1e20 x.l=0 x.h=0.7 y.l=0 y.h=0 char.l=0.129 ratio=0.6
+ doping gauss n.type conc=1e20 x.l=3.35 x.h=4.05 y.l=0 y.h=0 char.l=0.129 ratio=0.6
+ interface dom=2 nei=1 x.l=0.80 x.h=3.25 layer.width=0
+ models auger transmob srh surfmob",
    );
    close(column(&found, "i(vd)")[0], -4.853_310_772e-10, 2e-3);
    close(column(&found, "i(vb)")[0], 6.618_456_489e-10, 2e-3);
}

/// The temperature changes the Debye length, and with it how far a surface layer reaches. The
/// derivatives in the circuit once stayed those of the first layer.
#[test]
fn a_changed_temperature_is_as_good_as_the_first_one() {
    let current = |of_element: &str, changed: Option<f64>| {
        let deck = format!(
            "test\nVD d 0 1\nVG g 0 2 ac 1\nVB b 0 -1\nM1 d g 0 b gated {of_element}
.ac lin 1 10g 10g\n{MODELS}\n.end\n"
        );
        let (session, loaded) = Session::parse("deck.cir".into(), deck, &[]);
        let mut session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
        if let Some(value) = changed {
            let setting = DeviceSetting { instance: "m1".into(), parameter: "temp".into(), value };
            session.alter(&setting).unwrap();
        }
        let cancel = CancelToken::default();
        let points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
        let wave = column(&points[0].analyses[0].tables[0], "i(vd)");
        [wave[0], wave[1]]
    };
    all_close(&current("", Some(150.0)), &current("temp=150", None), 1e-9);
}

/// Few holes beside 1e20 electrons in a cubic centimetre have more rounding errors than such an
/// `abstol` allows in their own equation, but no current depends on them.
#[test]
fn a_tight_tolerance_of_currents_is_none_for_concentrations() {
    let found = table(
        "\
.options gmin=1e-20 abstol=1e-13
VD d 0 -2
VG g 0 -0.6
VB b 0 1
M1 d g 0 b tight
.op
.model tight numos
+ x.mesh l=0 n=1
+ x.mesh l=0.6 n=4
+ x.mesh l=1 n=8
+ x.mesh l=1.54 n=14
+ x.mesh l=1.94 n=18
+ x.mesh l=2.54 n=21
+ y.mesh l=-0.0088 n=1
+ y.mesh l=0 n=3
+ y.mesh l=0.008 n=8
+ y.mesh l=0.08 n=14
+ y.mesh l=1.2 n=21
+ domain num=1 material=1 y.h=0
+ domain num=2 material=2 y.l=0
+ material num=1 oxide
+ material num=2 silicon tn=1e-7 tp=1e-7
+ electrode num=1 x.l=2.04 x.h=2.54 y.l=0 y.h=0
+ electrode num=2 x.l=0.7 x.h=1.84 iy.l=1 iy.h=1
+ electrode num=3 x.l=0 x.h=0.5 y.l=0 y.h=0
+ electrode num=4 y.l=1.2 y.h=1.2
+ contact num=2 workf=5.2
+ doping unif n.type conc=1.984e+17
+ doping gauss p.type conc=1e20 x.l=0 x.h=0.7 y.l=0 y.h=0 char.l=0.068 ratio=0.8
+ doping gauss p.type conc=1e20 x.l=1.84 x.h=2.54 y.l=0 y.h=0 char.l=0.068 ratio=0.6
+ models bgn auger srh",
    );
    close(column(&found, "i(vd)")[0], 4.535_091_683e-4, 1e-3);
}

/// ngspice finds no convergence there. Behind a resistor the voltage stays where it is.
#[test]
fn a_diode_breaks_down_and_stays_there() {
    let deck = "V1 k 0 0\nR1 k c 1meg\nD1 0 c side\n.dc v1 35 60 25";
    let deck = format!("test\n{deck}\n{MODELS}\n.end\n");
    let deck = deck.replacen("concmob fieldmob", "concmob fieldmob avalanche", 1);
    let (session, loaded) = Session::parse("deck.cir".into(), deck, &[]);
    let session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    let points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    let outcome = &points[0].analyses[0];
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    let [at_break, beyond] = column(&outcome.tables[0], "v(c)") else { panic!() };
    close(*at_break, 28.67, 5e-3);
    assert!(beyond > at_break && beyond - at_break < 0.1, "{at_break} {beyond}");
}
