//! Diodes with a node for their own temperature.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::CancelToken;
use ohmic_session::{AnalysisOutcome, BatchSettings, Session};

fn run(deck: &str) -> AnalysisOutcome {
    let (session, loaded) = Session::parse("deck.cir".into(), format!("deck\n{deck}\n"), &[]);
    let session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    points.remove(0).analyses.remove(0)
}

fn last(outcome: &AnalysisOutcome, name: &str) -> f64 {
    let table = &outcome.tables[0];
    let column = table.info.variables.iter().position(|v| v.name == name).unwrap();
    *table.columns[column].last().unwrap()
}

const DIODE: &str = "v1 a 0 2
r1 a b 1
d1 b 0 tj dm thermal
.model dm d(is=1e-14 rs=0.5 rth0=20 cth0=1m trs1=2m)
";

/// The numbers are those of ngspice 47.
#[test]
fn a_diode_heats_itself() {
    let result = run(&format!("{DIODE}.op"));
    for (name, expected) in [("v(b)", 1.213_041), ("v(tj)", 19.092_27), ("i(v1)", -0.786_959)] {
        let value = last(&result, name);
        assert!((value - expected).abs() < 2e-6 * expected.abs(), "{name}: {value}");
    }
}

/// Above about 1080 K the built-in potential of the junction would be negative, but it still
/// conducts. The numbers are those of ngspice 47 in the manner of `examples/soa`.
#[test]
fn a_very_hot_diode_still_follows_its_laws() {
    for capacitance in ["0", "100p"] {
        let result = run(&format!(
            "v1 1 0 0.8\nd1 1 0 tj dm thermal\nrtj tj 0 100\n\
             .model dm d(rs=200m rth0=1e6 cjo={capacitance})\n.dc v1 0.8 2 0.02"
        ));
        for (name, expected) in [("v(tj)", 1_999.572_5), ("i(v1)", -9.999_862_71)] {
            let value = last(&result, name);
            assert!((value - expected).abs() < 1e-3 * expected.abs(), "{name}: {value}");
        }
    }
}

/// `tikf` leaves no knee current 250 K above 27 °C, so the diode comes close to that and no further.
#[test]
fn a_falling_knee_current_is_followed_to_its_end() {
    let result = run("v1 in 0 1\nr1 in a 0.2\nd1 a 0 tj dm thermal\n\
         .model dm d(is=1e-12 n=1.2 rs=0.05 rth0=50 ikf=5 tikf=-0.004)\n.dc v1 1 2 0.1");
    let table = &result.tables[0];
    let column = |name: &str| {
        &table.columns[table.info.variables.iter().position(|v| v.name == name).unwrap()]
    };
    let (rises, volts, currents) = (column("v(tj)"), column("v(a)"), column("i(v1)"));
    assert_eq!(rises.len(), 11);
    assert!(rises.is_sorted() && rises[10] < 250.0, "{rises:?}");
    // Far above its knee the current is the root of an exponential times the knee current.
    for ((rise, volts), current) in rises.iter().zip(volts).zip(currents) {
        let kelvin = 300.15 + rise;
        let vt = 1.2 * 1.380_649e-23 * kelvin / 1.602_176_634e-19;
        let growth = 3.0 / 1.2 * (kelvin / 300.15).ln() + 1.11 / vt * (kelvin / 300.15 - 1.0);
        let ideal = 1e-12 * ((volts + current * 0.05) / vt + growth).exp();
        let expected = ideal / (1.0 + (ideal / (5.0 * (1.0 - 0.004 * rise))).sqrt());
        assert!((expected / -current - 1.0).abs() < 2e-2, "{rise}: {current} {expected}");
    }
}

/// The power flows into the thermal resistance and capacitance.
#[test]
fn heat_is_stored() {
    let voltage = "v1 a 0 2\nr1 a b 1\n";
    // A fixed source of heat stands in for the diode, whose power is small.
    let deck = DIODE.replace(voltage, "i1 0 b 0\ni2 0 tj 1\n");
    let result = run(&format!("{deck}r9 b 0 1\n.tran 0.1m 20m uic"));
    let expected = 20.0 * (1.0 - (-1.0_f64).exp());
    let value = last(&result, "v(tj)");
    assert!((value - expected).abs() < 1e-2 * expected, "{value}");
}

/// In small signals the temperature follows slowly.
#[test]
fn the_resistance_of_a_heated_diode_depends_on_the_frequency() {
    let deck = DIODE.replace("v1 a 0 2", "v1 a 0 2 ac 1");
    let slow = run(&format!("{deck}.ac lin 1 1m 1m"));
    let fast = run(&format!("{deck}.ac lin 1 1meg 1meg"));
    // Real and imaginary parts follow each other.
    let table = |outcome: &AnalysisOutcome| {
        let variables = &outcome.tables[0].info.variables;
        outcome.tables[0].columns[variables.iter().position(|v| v.name == "v(b)").unwrap()][0]
    };
    // The slope of two operating points beside each other.
    let at = |volts: f64| {
        last(&run(&format!("{}.op", DIODE.replace("v1 a 0 2", &format!("v1 a 0 {volts}")))), "v(b)")
    };
    let slope = (at(2.001) - at(1.999)) / 0.002;
    assert!((table(&slow) - slope).abs() < 1e-4 * slope, "{} {slope}", table(&slow));
    assert!(table(&fast) > slope + 5e-3, "{} {slope}", table(&fast));
}

#[test]
fn a_third_node_and_thermal_belong_together() {
    for (line, expected) in
        [("d1 b 0 tj dm", "needs the word `thermal`"), ("d1 b 0 dm thermal", "needs a third node")]
    {
        let deck = format!("deck\n{}.op\n", DIODE.replace("d1 b 0 tj dm thermal", line));
        let (session, loaded) = Session::parse("deck.cir".into(), deck, &[]);
        assert!(session.is_none());
        let text = format!("{:?}", loaded.diagnostics);
        assert!(text.contains(expected), "{text}");
    }
}
