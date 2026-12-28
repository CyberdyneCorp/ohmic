//! Diodes that are simulated from their doping. Reference values come from ngspice 47,
//! built with CIDER.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::CancelToken;
use ohmic_results::Table;
use ohmic_session::{AnalysisOutcome, BatchSettings, Session};

const MODEL: &str = ".model step numd level=1
+ options defa=1p
+ x.mesh loc=0  n=1
+ x.mesh loc=2  n=101
+ domain num=1 material=1
+ material num=1 silicon tn=1u tp=1u
+ doping unif n.type conc=1e16 x.l=0 x.h=2
+ doping gauss p.type conc=1e19 x.l=0 x.h=0 char.l=0.2
+ doping gauss n.type conc=1e19 x.l=2 x.h=2 char.l=0.2
+ models srh auger bgn conctau concmob fieldmob aval
";

/// The outcome of the only analysis of a circuit, and the warnings about it.
fn run(circuit: &str) -> (AnalysisOutcome, Vec<String>) {
    let deck = format!("test\n{circuit}\n{MODEL}.end\n");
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

#[test]
fn the_operating_point_is_that_of_ngspice() {
    let found = table(
        "V1 a 0 0.7
D1 a 0 step area=100
D2 a 0 step area=100 temp=100
.op
.save @d1[id] @d1[g11] @d1[c11] @d2[id] @d2[g11] i(v1)",
    );
    for (name, expected) in [
        ("@d1[id]", 6.429_362e-6),
        ("@d1[g11]", 2.463_037e-4),
        ("@d1[c11]", 2.533_166e-12),
        ("@d2[id]", 4.372_534e-4),
        ("@d2[g11]", 1.295_576e-2),
        ("i(v1)", -4.436_83e-4),
    ] {
        close(column(&found, name)[0], expected, 1e-3);
    }
}

/// Newton iteration once went to and fro between far too much current and none.
#[test]
fn a_resistor_limits_the_current_at_any_voltage() {
    for (volts, diode) in [("5.8", "D1 a 0"), ("1000", "D1 a 0"), ("-1000", "D1 0 a")] {
        let circuit = format!("V1 in 0 {volts}\nR1 in a 1k\n{diode} step area=100\n.op");
        let found = table(&circuit);
        let drop = column(&found, "v(a)")[0].abs();
        assert!((0.8..5.0).contains(&drop), "{volts}: {drop}");
        let current = (volts.parse::<f64>().unwrap() - column(&found, "v(a)")[0]) / 1e3;
        close(column(&found, "i(v1)")[0], -current, 1e-9);
    }
}

/// The device cannot find this alone: at breakdown one voltage has many currents.
#[test]
fn a_diode_in_breakdown_holds_its_voltage() {
    let found = table("V1 in 0 0\nR1 in a 10k\nD1 a 0 step area=100\n.dc v1 -100 -40 20");
    let (voltages, currents) = (column(&found, "v(a)"), column(&found, "i(v1)"));
    let supplies = [-100.0, -80.0, -60.0, -40.0];
    for ((supply, voltage), current) in supplies.into_iter().zip(voltages).zip(currents) {
        assert!((-37.8..-37.6).contains(voltage), "{voltage} at {supply}");
        close(*current, (voltage - supply) / 1e4, 1e-6);
    }
}

/// Beyond 38.1 V the voltage falls while the current grows, so 38 V have three states.
#[test]
fn a_diode_in_breakdown_takes_the_least_current_of_a_voltage() {
    let found = table("V1 a 0 -38\nD1 a 0 step area=100\n.op\n.save i(v1) @d1[id]");
    // A current source finds the voltage of this current.
    close(column(&found, "i(v1)")[0], 0.039_511, 1e-3);
    close(column(&found, "@d1[id]")[0], -0.039_511, 1e-3);
    let driven = table("I1 a 0 0.039511\nD1 a 0 step area=100\n.op\n.save v(a)");
    close(column(&driven, "v(a)")[0], -38.0, 1e-5);
}

/// In ngspice, `.dc temp` leaves the device behind. This is its value with `.options temp`.
/// Nothing but the device limits the current here. The search for it took minutes, since the
/// potentials moved at most one volt in each iteration.
#[test]
fn an_ideal_source_beyond_breakdown_ends_soon() {
    let start = std::time::Instant::now();
    for (volts, current) in [("-38.5", 5.690_59), ("-400", 5.802_54e3)] {
        let found = table(&format!("V1 a 0 {volts}\nD1 a 0 step area=100\n.op"));
        close(column(&found, "i(v1)")[0], current, 1e-4);
    }
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
}

#[test]
fn a_sweep_of_the_temperature_reaches_the_device() {
    let found = table("V1 a 0 0.5\nD1 a 0 step area=100\n.dc temp 27 100 73\n.save i(v1)");
    let alone = table("V1 a 0 0.5\nD1 a 0 step area=100\n.options temp=100\n.op\n.save i(v1)");
    let swept = column(&found, "i(v1)");
    close(swept[1], column(&alone, "i(v1)")[0], 1e-6);
    assert!(swept[1] / swept[0] > 100.0, "{swept:?}");
}

#[test]
fn small_signals_are_those_of_ngspice() {
    let circuit = "V1 a 0 dc 0.7 ac 1\nD1 a 0 step area=100\n.ac dec 1 1meg 10g\n.save i(v1)";
    let found = table(circuit);
    let first = column(&found, "i(v1)");
    let [re, im] = [first[0], first[1]];
    // At low frequencies the conductance and the capacitance of the operating point.
    close(-re, 2.463_037e-4, 1e-3);
    close(-im / (std::f64::consts::TAU * 1e6), 2.533_166e-12, 1e-3);
}

#[test]
fn the_capacitor_discharges_as_in_ngspice() {
    let found =
        table("C1 a 0 1n ic=0.6\nR1 a 0 1k\nD1 a 0 step area=100\n.tran 10n 1u uic\n.save v(a)");
    let (time, voltage) = (&found.columns[0], column(&found, "v(a)"));
    let at = |wanted: f64| {
        let next = time.iter().position(|time| *time >= wanted).unwrap();
        let share = (wanted - time[next - 1]) / (time[next] - time[next - 1]);
        voltage[next - 1] + share * (voltage[next] - voltage[next - 1])
    };
    close(at(1e-9), 0.599_371, 1e-4);
    close(at(0.3e-6), 0.444_474, 1e-4);
}

#[test]
fn no_charge_is_lost_when_the_diode_switches() {
    let found = table(
        "V1 in 0 pulse(0 5 1n 0.1n 0.1n 5n 1)
R1 in a 1k
D1 a k step area=100
V2 k 0 0
.tran 0.05n 10n",
    );
    let (into, out) = (column(&found, "i(v1)"), column(&found, "i(v2)"));
    let largest = into.iter().fold(0.0, |most: f64, value| most.max(value.abs()));
    for (into, out) in into.iter().zip(out) {
        assert!((into + out).abs() < 1e-9 * largest, "{into:e} and {out:e}");
    }
    // It still conducts after the voltage is gone, now backwards.
    assert!(into.iter().any(|value| *value > 1e-4), "{largest:e}");
}

#[test]
fn the_multiplier_is_an_area() {
    let current = |size: &str| {
        let circuit = format!("V1 a 0 0.6\nD1 a 0 step {size}\n.op\n.save i(v1)");
        column(&table(&circuit), "i(v1)")[0]
    };
    close(current("area=2 m=3"), 6.0 * current(""), 1e-9);
}

#[test]
fn results_say_what_they_lack() {
    let devices = "V1 a 0 0.6\nD1 a 0 step";
    let port = devices.replace("0.6", "0.6 portnum 1 z0 50");
    for (circuit, analysis) in
        [(devices, ".noise v(a) V1 dec 1 1 10"), (&*port, ".sp dec 1 1meg 10meg 1")]
    {
        let (_, warnings) = run(&format!("{circuit}\n{analysis}"));
        let is_said = |text: &String| text.contains("leaves out the noise of `d1`");
        assert!(warnings.iter().any(is_said), "{analysis}: {warnings:?}");
    }
    let (_, warnings) = run(&format!("{devices}\n.tran 1n 5n\n.save @d1[id] @d1[area]"));
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("`id` of `d1` is only known at rest"), "{warnings:?}");
}

/// Where the junction is empty, formulas of integration and a sum of harmonics leave
/// concentrations slightly below zero. Newton iteration once never ended because of them.
#[test]
fn harmonic_balance_agrees_with_shooting() {
    let circuit = "V1 in 0 sin(0 0.2 100meg)\nR1 in a 1k\nD1 a 0 step area=100\n";
    let swing = |analysis: &str, table: usize| {
        let mut outcome = run(&format!("{circuit}{analysis}\n.save i(v1)")).0;
        assert!(outcome.error.is_none(), "{analysis}: {:?}", outcome.error);
        let found = outcome.tables.remove(table);
        let current = column(&found, "i(v1)");
        [f64::max, f64::min].map(|pick| current.iter().copied().reduce(pick).unwrap())
    };
    let (balance, shooting) = (swing(".hb 100meg 7", 1), swing(".pss 100meg 10n a 64 7", 0));
    for (balance, shooting) in balance.into_iter().zip(shooting) {
        close(balance, shooting, 1e-2);
    }
}
