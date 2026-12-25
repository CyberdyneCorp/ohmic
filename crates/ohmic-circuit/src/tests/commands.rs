use ohmic_device::{
    AnalysisSpec, DcSweep, FrequencySweep, GateChargeModel, Integration, SweepScale,
};

use super::*;

const CIRCUIT: &str = "V1 in 0 1\nR1 in out 1\nC1 out 0 1\n";

fn requests(text: &str) -> command::Requests {
    clean(&format!("{CIRCUIT}{text}")).elaborator.requests
}

#[test]
fn analyses_in_order() {
    let deck = clean(&format!(
        "{CIRCUIT}.param f=1k\n.op\n.dc V1 0 5 0.5 temp 100 -40 -20\n.tran 1n 1u\n\
         .tran 1n 1u 0.5u 2n UIC\n.ac dec 10 1 {{f*1k}}\n.ac lin 1 0 0\n.noise v(out,in) v1 oct 3 1 10"
    ));
    let sweep =
        |target: &str, start, stop, step| DcSweep { target: target.to_owned(), start, stop, step };
    let frequencies = |scale, points, start, stop| FrequencySweep { scale, points, start, stop };
    assert_eq!(
        deck.elaborator.requests.analyses,
        [
            AnalysisSpec::Op,
            AnalysisSpec::Dc(vec![sweep("v1", 0.0, 5.0, 0.5), sweep("temp", 100.0, -40.0, -20.0)]),
            AnalysisSpec::Tran { step: 1e-9, stop: 1e-6, start: 0.0, max_step: None, uic: false },
            AnalysisSpec::Tran {
                step: 1e-9,
                stop: 1e-6,
                start: 0.5e-6,
                max_step: Some(2e-9),
                uic: true
            },
            AnalysisSpec::Ac(frequencies(SweepScale::Decade, 10, 1.0, 1e6)),
            AnalysisSpec::Ac(frequencies(SweepScale::Linear, 1, 0.0, 0.0)),
            AnalysisSpec::Noise {
                output: [deck.node("out"), deck.node("in")],
                source: "v1".to_owned(),
                sweep: frequencies(SweepScale::Octave, 3, 1.0, 10.0),
            },
        ]
    );
}

#[test]
fn options() {
    let deck = clean(&format!(
        "{CIRCUIT}.param tol=1e-4\n.options reltol={{tol}} abstol=1p method=GEAR maxord=3 itl1=500\n\
         .option tnom=25 temp=40 moscharge=conserving\n.temp 85"
    ));
    let options = deck.elaborator.options;
    assert_eq!((options.reltol, options.abstol, options.itl1), (1e-4, 1e-12, 500));
    assert_eq!((options.method, options.max_order), (Integration::Gear, 3));
    assert_eq!(options.gate_charge, GateChargeModel::Conserving);
    assert!((options.temperature - 358.15).abs() < 1e-9);
    assert!((options.nominal_temperature - 298.15).abs() < 1e-9);
}

#[test]
fn initial_voltages() {
    let deck = clean(
        ".subckt s a\nR1 a b 1\nR2 b 0 1\n.ic v(b)=3\n.ends\nX1 n s\nR0 n 0 1\n\
         .ic v(n)={1+1} V(x1.b)=4\n.nodeset v(n)=5",
    );
    let (n, b) = (deck.node("n"), deck.node("x1.b"));
    let requests = deck.elaborator.requests;
    assert_eq!(requests.initial_conditions, [(b, 3.0), (n, 2.0), (b, 4.0)]);
    assert_eq!(requests.nodesets, [(n, 5.0)]);
}

#[test]
fn saved_variables() {
    let found = requests(
        ".save V(out) i(V1)\n.print tran v(OUT) v(in,out) v1#branch in\n.plot ac vdb(out) mag(v(in))",
    );
    assert_eq!(found.saves, ["v(out)", "i(v1)", "v(in,out)", "v(in)", "vdb(out)", "mag(v(in))"]);
    assert_eq!(requests(".save all").saves, ["all"]);
}

#[test]
fn measurements_keep_their_text() {
    let deck = clean(&format!("{CIRCUIT}.MEAS tran Rise TRIG v(out) VAL='0.1*x'\n+ rise=1"));
    let measures = &deck.elaborator.requests.measures;
    let (text, span) = &measures[0];
    assert_eq!(text, "tran Rise TRIG v(out) VAL='0.1*x' rise=1");
    assert!(deck.text[span.start as usize..].starts_with("tran Rise"));
    assert_eq!(&deck.text[span.end as usize - 6..span.end as usize], "rise=1");
}

#[test]
fn title_statement() {
    assert_eq!(requests(".title Better Title").title.as_deref(), Some("Better Title"));
}

#[test]
fn parameter_steps() {
    let steps = |text: &str| {
        let deck = clean(&format!("{CIRCUIT}.param r=1 n=3\n.step {text}"));
        deck.elaborator.requests.steps
    };
    for (text, expected) in [
        ("param r 1 2 0.5", vec![1.0, 1.5, 2.0]),
        ("param r 0 1 {1/n}", vec![0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0]),
        ("param r 5 0 -2", vec![5.0, 3.0, 1.0]),
        ("param r 1 1 0", vec![1.0]),
        ("PARAM R LIST 1k 5 {n}", vec![1000.0, 5.0, 3.0]),
        ("lin param r 1 3 1", vec![1.0, 2.0, 3.0]),
        ("param r list 4", vec![4.0]),
    ] {
        assert_eq!(steps(text), [("r".to_owned(), expected)], "{text}");
    }
    let decades = steps("dec param r 1 100 2");
    let expected = [1.0, 10f64.sqrt(), 10.0, 1000f64.sqrt(), 100.0];
    assert_eq!(decades[0].1.len(), 5);
    for (value, expected) in decades[0].1.iter().zip(expected) {
        assert!((value / expected - 1.0).abs() < 1e-14, "{value} {expected}");
    }
    assert_eq!(steps("param r oct 1 8 1")[0].1.len(), 4);
}
