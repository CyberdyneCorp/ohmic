use ohmic_device::{ElementKind, Modulation, PulseFilter, SourceSpec, Waveform};

use super::*;

/// The code of the only problem of a netlist.
fn code(body: &str) -> &'static str {
    let problems = problems(body);
    assert_eq!(problems.len(), 1, "{problems:?}");
    problems[0].0
}

#[test]
fn passive_elements() {
    let deck = clean(
        ".param rv=2k cv='1u*2'\n.model rm r (rsh=50)\n.model lm l tc1=1\n\
         R1 a 0 1K tc=0.1,0.2\nR2 (a,b) rv m=3\nR3 a gnd rm l=10u w=2*cv\nR4 a b rm 5\n\
         R5 a b 7 rm\nR6 a b r='rv*2' temp=50\nC1 a 0 {cv} ic=1\nC2 a 0 c=1p\n\
         L1 a 0 1m ic=2\nL2 b 0 lm 3m",
    );
    let resistor = |name: &str| {
        let spec = deck.spec(name);
        let ElementKind::Resistor { value } = spec.kind else { panic!("{spec:?}") };
        (value, spec.model.as_ref().map(|card| card.name.clone()), show(&spec.params))
    };
    let model = Some("rm".to_owned());
    assert_eq!(resistor("r1"), (Some(1000.0), None, "tc1=0.1 tc2=0.2".to_owned()));
    assert_eq!(resistor("r2"), (Some(2000.0), None, "m=3".to_owned()));
    assert_eq!(resistor("r3"), (None, model.clone(), "l=0.00001 w=0.000004".to_owned()));
    assert_eq!(resistor("r4"), (Some(5.0), model.clone(), String::new()));
    assert_eq!(resistor("r5"), (Some(7.0), model, String::new()));
    assert_eq!(resistor("r6"), (Some(4000.0), None, "temp=50".to_owned()));
    assert_eq!(deck.terminals("r2"), ["a", "b"]);
    assert_eq!(deck.terminals("r3"), ["a", "0"]);
    assert!(matches!(deck.spec("c1").kind, ElementKind::Capacitor { value: Some(v) } if v == 2e-6));
    assert_eq!(show(&deck.spec("c1").params), "ic=1");
    assert!(
        matches!(deck.spec("c2").kind, ElementKind::Capacitor { value: Some(v) } if v == 1e-12)
    );
    assert!(matches!(deck.spec("l2").kind, ElementKind::Inductor { value } if value == 3e-3));
}

#[test]
fn models_of_ngspice_have_parameters_of_their_elements() {
    let deck = clean(
        ".model rm r (r=1k scale=3 m=2 dtemp=10 ac=5)\n.model cm c (cap=1u m=4)\n\
         .subckt two a\nC2 a 0 cm\n.ends\nX1 a two m=3\n\
         R1 a 0 rm\nR2 a 0 rm m=5 temp=40\nC1 a 0 cm",
    );
    let params = |name: &str| show(&deck.spec(name).params);
    assert_eq!(params("r1"), "m=2 scale=3 dtemp=10 ac=5");
    assert_eq!(params("r2"), "m=5 temp=40 scale=3 ac=5");
    assert_eq!(params("c1"), "m=4");
    assert_eq!(params("x1.c2"), "m=12");
}

#[test]
fn coils_have_an_inductance_from_their_size() {
    // What ngspice 47 gives for these cards.
    for (card, element, henries) in [
        ("ind=3n", "", 3e-9),
        ("dia=1e-2 length=5e-2 mu=10", "nt=100", 1.141_144e-3 / std::f64::consts::TAU),
        ("csect=1e-4 length=5e-2 mu=10", "nt=100", 1.437_875e-3 / std::f64::consts::TAU),
        ("dia=5e-2 length=1e-2 nt=10", "", 4.958_297e-5 / std::f64::consts::TAU),
    ] {
        let deck = clean(&format!("L1 a 0 lm {element}\n.model lm l ({card})\nR1 a 0 1"));
        let ElementKind::Inductor { value } = deck.spec("l1").kind else { panic!() };
        assert!((value / henries - 1.0).abs() < 1e-6, "{card}: {value}");
    }
    assert_eq!(code("L1 a 0 lm nt=5\n.model lm l (mu=10)\nR1 a 0 1"), "E0602");
    assert_eq!(code("L1 a 0 1u nt=5\nR1 a 0 1"), "W0601");
    assert_eq!(code("L1 a 0 lm nt=5\n.model lm l (ind=1u)\nR1 a 0 1"), "W0601");
}

#[test]
fn tables_after_two_nodes_and_resistors_without_noise() {
    let deck = clean("E1 b 0 a 0 table=(0, 0, 1, 1, 2, 4)\nR1 a b r={1+v(a)} noisy=0\nR2 a 0 1");
    assert!(matches!(deck.spec("e1").kind, ElementKind::BehavioralVoltage(_)));
    clean("V1 a 0 1\nR1 a 0 r={1+v(a)} noisy=1\nR2 a 0 1");
}

#[test]
fn coupled_inductors() {
    // The coupling comes first: order does not matter.
    let deck = clean("K1 L1 L2 0.5\nL1 a 0 4m\nL2 b 0 1m\nL3 c 0 9m\nK2 l1 l2 l3 -0.1");
    let coupling = |name: &str| {
        let ElementKind::Coupling { branches, mutual } = deck.spec(name).kind else { panic!() };
        (branches, mutual)
    };
    let (branches, mutual) = coupling("k1");
    assert_eq!(branches, [deck.branch("l1"), deck.branch("l2")]);
    assert!((mutual - 1e-3).abs() < 1e-18);
    assert!((coupling("k2#l1#l3").1 + 6e-4).abs() < 1e-17);
    assert!((coupling("k2#l2#l3").1 + 3e-4).abs() < 1e-17);
    // As ngspice takes them, with a message.
    for (values, mutual) in [("1m 1m 1.005", 1.005e-3), ("1m -4m 0.5", 1e-3)] {
        let [a, b, k] = [0, 1, 2].map(|index| values.split(' ').nth(index).unwrap());
        let text = format!("L1 a 0 {a}\nL2 b 0 {b}\nK1 L1 L2 {k}\nR1 a b 1");
        let deck = compile(&text);
        assert_eq!(deck.diagnostics.iter().map(|d| d.code).collect::<Vec<_>>(), ["W0606"]);
        let kind = &deck.spec("k1").kind;
        assert!(
            matches!(kind, ElementKind::Coupling { mutual: m, .. } if (m - mutual).abs() < 1e-15)
        );
    }
}

#[test]
fn couplings_that_are_not_possible_together() {
    let coils = "L1 a 0 1m\nL2 b 0 4m\nL3 c 0 9m\nL4 d 0 1m\nL5 e 0 1m\nR1 a b 1\nR2 b c 1\nR3 c d 1\n\
                 R4 d e 1\n";
    // The third coefficient may reach k12 k23 + sqrt((1 - k12^2) (1 - k23^2)) = 0.98989886...
    for (text, is_possible) in [
        ("K1 L1 L2 0.96\nK2 L2 L3 0.99\nK3 L1 L3 0.9898988607", true),
        ("K1 L1 L2 0.96\nK2 L2 L3 0.99\nK3 L1 L3 0.9898988608", false),
        // A pair without a `K`, also when it joins two systems.
        ("K1 L1 L2 0.9\nK2 L1 L3 0.9", false),
        ("K1 L1 L2 0.7\nK2 L1 L3 0.7", true),
        ("K1 L1 L2 0.9\nK2 L3 L4 0.9\nK3 L2 L3 0.9", false),
        ("K1 L1 L2 1\nK2 L3 L4 1\nK3 L4 L5 0", true),
        // On the limit, and all but one of the signs right.
        ("K1 L1 L2 L3 L4 L5 1", true),
        ("K1 L1 L2 1\nK2 L2 L3 1\nK3 L1 L3 -1", false),
        ("K1 L1 L2 1\nK2 L2 L3 -1\nK3 L1 L3 -1", true),
        ("K1 L1 L2 1\nK2 L2 L3 0.5\nK3 L1 L3 0.49", false),
        // Two for one pair add.
        ("K1 L1 L2 0.6\nK2 L2 L1 0.6", false),
        ("K1 L1 L2 0.6\nK2 L2 L1 0.4", true),
    ] {
        let deck = compile(&format!("{coils}{text}"));
        let codes: Vec<_> = deck.diagnostics.iter().map(|d| d.code).collect();
        assert_eq!(codes, if is_possible { vec![] } else { vec!["W0606"] }, "{text}");
    }
}

fn source(text: &str) -> SourceSpec {
    match &clean(&format!("{text}\n.tran 1n 2u")).spec("v1").kind {
        ElementKind::VoltageSource(spec) => (**spec).clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn source_values() {
    let plain = |dc, ac_magnitude, ac_phase| SourceSpec {
        dc: Some(dc),
        ac_magnitude,
        ac_phase,
        ..SourceSpec::default()
    };
    for (text, expected) in [
        ("V1 a 0", plain(0.0, None, 0.0)),
        ("V1 a 0 5", plain(5.0, None, 0.0)),
        ("V1 a 0 dc {2+3} ac 1 90", plain(5.0, Some(1.0), 90.0)),
        ("V1 a 0 dc=5 ac=2,45", plain(5.0, Some(2.0), 45.0)),
        ("V1 a 0 dc", plain(0.0, None, 0.0)),
        ("V1 a 0 ac", plain(0.0, Some(1.0), 0.0)),
        ("V1 a 0 ac 0", plain(0.0, Some(0.0), 0.0)),
        ("V1 a 0 ac 1 dc 3", plain(3.0, Some(1.0), 0.0)),
    ] {
        assert_eq!(source(text), expected, "{text}");
    }
    let mixed = source("V1 a 0 5 sin(1 2 1k) ac 1");
    assert_eq!((mixed.dc, mixed.ac_magnitude), (Some(5.0), Some(1.0)));
    assert!(matches!(mixed.waveform, Some(Waveform::Sin { .. })));
    assert_eq!(source("V1 a 0 sin 1 2 1k ac 1").dc, None);
}

#[test]
fn waveform_defaults_are_those_of_ngspice() {
    // The step is 1 ns and the stop time 2 us.
    let (step, stop) = (1e-9, 2e-6);
    let sin = |freq, phase| Waveform::Sin { vo: 0.0, va: 1.0, freq, td: 0.0, theta: 0.0, phase };
    let pulses =
        |tr, tf, pw, per, np| Waveform::Pulse { v1: 0.0, v2: 5.0, td: 1e-6, tr, tf, pw, per, np };
    let pulse = |tr, tf, pw, per| pulses(tr, tf, pw, per, f64::INFINITY);
    for (text, expected) in [
        ("sin(0 1)", sin(1.0 / stop, 0.0)),
        ("sin(0 1 0)", sin(1.0 / stop, 0.0)),
        ("sine 0 1 1k 0 0 90", sin(1e3, 90.0)),
        ("pulse(0 5 1u)", pulse(step, step, stop, stop)),
        ("pulse (0, 5, 1u, 0, 0, 0, 0)", pulse(step, step, 0.0, stop)),
        ("PULSE 0 5 1u 2n 3n", pulse(2e-9, 3e-9, 0.0, stop)),
        ("pulse(0 5 1u 2n 3n 4n 5n 0)", pulse(2e-9, 3e-9, 4e-9, 5e-9)),
        ("pulse(0 5 1u 2n 3n 4n 5n -1)", pulse(2e-9, 3e-9, 4e-9, 5e-9)),
        ("pulse(0 5 1u 2n 3n 4n 5n 2.5)", pulses(2e-9, 3e-9, 4e-9, 5e-9, 2.5)),
        ("exp(0 1)", exp(step, step, 2.0 * step, step)),
        ("exp(0 1 1u 2u 3u 4u)", exp(1e-6, 2e-6, 3e-6, 4e-6)),
        ("sffm(0 1 1meg 2 10k)", sffm(1e6, 2.0, 1e4)),
        // 5/tstop and 500/tstop, with the index limited to their ratio.
        ("sffm(0 1)", sffm(5.0 / stop, 0.01, 500.0 / stop)),
    ] {
        assert_eq!(source(&format!("V1 a 0 {text}")).waveform, Some(expected), "{text}");
    }
}

fn exp(td1: f64, tau1: f64, td2: f64, tau2: f64) -> Waveform {
    Waveform::Exp { v1: 0.0, v2: 1.0, td1, tau1, td2, tau2 }
}

fn sffm(fc: f64, mdi: f64, fs: f64) -> Waveform {
    Waveform::Sffm { vo: 0.0, va: 1.0, fc, mdi, fs, td: 0.0, phases: [0.0; 2] }
}

#[test]
fn piecewise_linear_sources() {
    let points = vec![(0.0, 0.0), (1.0, 2.0), (3.0, 1.0)];
    for (text, repeat, delay) in [
        ("pwl(0 0 1 2 3 1)", None, 0.0),
        ("pwl(0 0, 1 2, 3 1) r=1 td=5", Some(1.0), 5.0),
        ("pwl 0 0 1 2 3 1 r=-1", None, 0.0),
    ] {
        let expected = Waveform::Pwl { points: points.clone(), repeat, delay };
        assert_eq!(source(&format!("V1 a 0 {text}")).waveform, Some(expected), "{text}");
    }
}

/// The settings of HSPICE, with patterns by name and as digits.
#[test]
fn modulated_sources() {
    let found = |text: &str| match source(&format!("V1 a 0 {text}")).waveform {
        Some(Waveform::Modulated(modulation)) => (*modulation).clone(),
        other => panic!("{text}: {other:?}"),
    };
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let expected = Modulation {
        amplitude: 0.5,
        frequency: 1e9,
        phase: 45.0,
        symbol: 2e-7,
        delay: 0.0,
        symbols: vec![[half, -half], [half, half]],
        filter: PulseFilter::Cosine(0.22),
    };
    for text in [
        "vmrf(amp=0.5 freq=1g phase=45 mod=QPSK filter=cos filcoef=0.22 rate=10meg bitstream=1011b)",
        "VMRF amp=0.5 freq=1g phase=45 filter=COS filcoef=0.22 rate=10meg bitstream=bh",
        "dc 1 vmrf (amp=0.5 freq=1g phase=45 filter=cos filcoef=0.22 rate=10meg bitstream=1011b) ac 1",
    ] {
        assert_eq!(found(text), expected, "{text}");
    }
    let plain = found("vmrf(freq=1g rate=10meg mod=bpsk bitstream=100b td=1u)");
    assert_eq!(plain.symbols, [[1.0, 0.0], [-1.0, 0.0], [-1.0, 0.0]]);
    assert_eq!((plain.symbol, plain.delay, plain.filter), (1e-7, 1e-6, PulseFilter::Hold));
    assert_eq!(found("vmrf(freq=1g rate=1 filter=gauss)").filter, PulseFilter::Gauss(0.3));
    assert_eq!(found("vmrf(freq=1g rate=1 filter=rcos)").filter, PulseFilter::RootCosine(0.35));
    // A register runs through all its states but zero, so it has one more 1 than 0.
    for (name, length) in [("prbs7", 127), ("prbs9", 511), ("prbs11", 2047), ("prbs15", 32767)] {
        let signal = found(&format!("vmrf(freq=1g rate=1 mod=bpsk bitstream={name})"));
        let sum: f64 = signal.symbols.iter().map(|symbol| symbol[0]).sum();
        assert_eq!((signal.symbols.len(), sum), (length, 1.0), "{name}");
        let pairs = found(&format!("vmrf(freq=1g rate=1 bitstream={name})"));
        assert_eq!(pairs.symbols.len(), length);
    }
    for wrong in [
        "vmrf(1 1g)",
        "vmrf(freq=1g)",
        "vmrf(rate=1meg)",
        "vmrf(freq=1g rate=1meg mod=qam)",
        "vmrf(freq=1g rate=1meg filter=boxcar)",
        "vmrf(freq=1g rate=1meg filter=cos filcoef=2)",
        "vmrf(freq=1g rate=1meg filcoef=0.3)",
        "vmrf(freq=1g rate=1meg filter=none filcoef=0.3)",
        "vmrf(freq=1g rate=1meg bitstream=0120b)",
        "vmrf(freq=1g rate=0)",
        "vmrf(freq=1g rate=1meg colour=red)",
    ] {
        assert_eq!(problems(&format!("V1 a 0 {wrong}\nR1 a 0 1")).len(), 1, "{wrong}");
    }
}

/// A program sets the values later, and can change the resistance.
#[test]
fn external_sources() {
    let empty = Some(Waveform::External { points: [].into() });
    let spec = source("V1 a 0 dc 2 external rser=30");
    assert_eq!((spec.waveform, spec.dc), (empty.clone(), Some(2.0)));
    assert_eq!(show(&clean("V1 a 0 external rser=30\nR1 a 0 1").spec("v1").params), "rser=30");
    let deck = clean("I1 a 0 external\nR1 a 0 1");
    let ElementKind::CurrentSource(spec) = &deck.spec("i1").kind else { panic!() };
    assert_eq!(spec.waveform, empty);
    for wrong in ["V1 a 0 external 5", "I1 a 0 external rser=30", "V1 a 0 5 rser=30"] {
        assert_eq!(problems(&format!("{wrong}\nR1 a 0 1")).len(), 1, "{wrong}");
    }
}

#[test]
fn linear_controlled_sources() {
    let deck =
        clean("V1 a 0 1\nE1 b 0 a 0 2\nG1 b 0 (a,b) 3 m=2\nF1 b 0 V1 4\nH1 c 0 v1 {5}\nR1 c b 1");
    let (a, b) = (deck.node("a"), deck.node("b"));
    let ground = Unknown::GROUND;
    assert!(
        matches!(deck.spec("e1").kind, ElementKind::Vcvs { control, gain } if control == [a, ground] && gain == 2.0)
    );
    assert!(
        matches!(deck.spec("g1").kind, ElementKind::Vccs { control, gain } if control == [a, b] && gain == 3.0)
    );
    assert_eq!(show(&deck.spec("g1").params), "m=2");
    let v1 = deck.branch("v1");
    assert!(
        matches!(deck.spec("f1").kind, ElementKind::Cccs { control, gain } if control == v1 && gain == 4.0)
    );
    assert!(
        matches!(deck.spec("h1").kind, ElementKind::Ccvs { control, gain } if control == v1 && gain == 5.0)
    );
}

#[test]
fn behavioral_sources() {
    let deck = clean(
        ".param k=3\n.func sq(x) {x*x}\nV1 a 0 1\nR1 b 0 1\n\
         B1 b 0 v = k*sq(v(a,b)) +\n+ time*temper\nB2 b 0 i=i(v1)*v(a) + v(0) tc1=0.1 m=2\n\
         B3 c 0 v={i(b1)}\nE1 c d VALUE = {v(a)*2}\nG1 c 0 cur='v(a)' m=2\nR2 c d 1",
    );
    let (a, b, v1) = (deck.node("a"), deck.node("b"), deck.branch("v1"));
    let (value, slopes) = deck.evaluate("b1", &[(a, 5.0), (b, 1.0)]);
    assert_eq!((value, slopes), (3.0 * 16.0 + 13.5, vec![(a, 24.0), (b, -24.0)]));
    let (value, slopes) = deck.evaluate("b2", &[(a, 5.0), (v1, 2.0)]);
    assert_eq!((value, slopes), (10.0, vec![(v1, 5.0), (a, 2.0)]));
    assert_eq!(show(&deck.spec("b2").params), "tc1=0.1 m=2");
    assert_eq!(deck.evaluate("b3", &[(deck.branch("b1"), 7.0)]).0, 7.0);
    assert_eq!(deck.evaluate("e1", &[(a, 7.0)]).0, 14.0);
    assert!(matches!(deck.spec("g1").kind, ElementKind::BehavioralCurrent(_)));
}

#[test]
fn gates_are_tables_of_the_smallest_or_largest_input() {
    let form = |kind: &str| {
        let text = format!(
            "V1 a 0 1\nV2 b 0 1\nR1 c 0 1\nE1 c 0 {kind}(2) a 0 b 0 (0.5, 0) (1, 1) (1.5, 3)"
        );
        let deck = clean(&text);
        [(0.75, 1.2), (0.0, 2.0)]
            .map(|(a, b)| deck.evaluate("e1", &[(deck.node("a"), a), (deck.node("b"), b)]).0)
    };
    // Values of ngspice 47 for `and` and `or`. Its `nand` and `nor` have the same values at
    // the points, but step from one to the next.
    assert_eq!(form("and"), [0.5, 0.0]);
    assert!((form("or")[0] - 1.8).abs() < 1e-12 && form("or")[1] == 3.0);
    assert_eq!(form("nand"), [2.0, 3.0]);
    assert!((form("nor")[0] - 0.6).abs() < 1e-12 && form("nor")[1] == 0.0);
    assert_eq!(problems("R1 c 0 1\nE1 c 0 and(1) c 0 1 2")[0].0, "E0602");
}

#[test]
fn polynomials_become_expressions() {
    let deck = clean(
        "V1 a 0 1\nV2 b 0 1\nR1 c 0 1\nE1 c 0 POLY(1) a 0 1 2 3\nE2 c 0 poly(1) a 0 4\n\
         G1 c 0 poly(2) a 0 b 0 1 2 3 4 5 6\nF1 c 0 poly(2) v1 v2 0 0 0 0 1\n\
         H1 d 0 POLY 1 v1 0 0 2\nR2 d 0 1\nE3 c d table {v(a)} = (0,0) (1,2) (2,2)",
    );
    let (a, b) = (deck.node("a"), deck.node("b"));
    let (i1, i2) = (deck.branch("v1"), deck.branch("v2"));
    assert_eq!(deck.evaluate("e1", &[(a, 2.0)]), (17.0, vec![(a, 14.0)]));
    assert_eq!(deck.evaluate("e2", &[(a, 2.0)]), (8.0, vec![(a, 4.0)]));
    // 1 + 2a + 3b + 4a² + 5ab + 6b²
    let (value, slopes) = deck.evaluate("g1", &[(a, 2.0), (b, 3.0)]);
    assert_eq!((value, slopes), (114.0, vec![(a, 33.0), (b, 49.0)]));
    assert_eq!(deck.evaluate("f1", &[(i1, 2.0), (i2, 3.0)]).0, 6.0);
    assert_eq!(deck.evaluate("h1", &[(i1, 3.0)]).0, 18.0);
    assert_eq!(deck.evaluate("e3", &[(a, 0.25)]), (0.5, vec![(a, 2.0)]));
}

#[test]
fn semiconductors_and_switches() {
    let deck = clean(
        ".model 1n4148 d(is=1n, n=1.5 mfg_code=\"X\")\n.model qn NPN bf=100\n.model jn njf\n\
         .model nch nmos level = 1 vto = 0.7\n.model sm sw(vt=1 ron=1)\n.model wm csw it=1m\n\
         .model zn nmf vto=-1\nZ1 c b 0 zn 2 m=3 ic=1,-0.5 off\n\
         D1 a 0 1N4148 2 off\nQ1 c b 0 qn\nQ2 c b 0 s qn 3 ic=0.6,5\nJ1 c b 0 jn area=2\n\
         M1 c b 0 0 nch w=10u l=1u ic=(1,2,3)\nV1 a 0 1\nS1 a b c 0 sm on\nW1 a b v1 wm\nR1 s b 1",
    );
    let d1 = deck.spec("d1");
    let card = d1.model.as_ref().unwrap();
    assert_eq!((card.name.as_str(), card.kind.as_str()), ("1n4148", "d"));
    assert_eq!(show(&card.params), "is=0.000000001 n=1.5 mfg_code=X");
    assert_eq!(show(&d1.params), "off=1 area=2");
    assert_eq!(deck.terminals("q1"), ["c", "b", "0"]);
    assert_eq!(deck.terminals("q2"), ["c", "b", "0", "s"]);
    assert_eq!(show(&deck.spec("q2").params), "ic=[0.6, 5.0] area=3");
    assert_eq!(show(&deck.spec("m1").params), "w=0.00001 l=0.000001 ic=[1.0, 2.0, 3.0]");
    assert_eq!(show(&deck.spec("s1").params), "on=1");
    assert_eq!(show(&deck.spec("z1").params), "m=3 ic=[1.0, -0.5] off=1 area=2");
    assert_eq!(deck.terminals("z1"), ["c", "b", "0"]);
    let (c, v1) = (deck.node("c"), deck.branch("v1"));
    assert!(
        matches!(deck.spec("s1").kind, ElementKind::VoltageSwitch { control } if control == [c, Unknown::GROUND])
    );
    assert!(
        matches!(deck.spec("w1").kind, ElementKind::CurrentSwitch { control } if control == v1)
    );
}

#[test]
fn physical_mesfets_and_hfets_have_a_length() {
    let deck = clean(
        ".model zm nmf level=3\n.model zh nhfet level=6\n.model zp phfet\n\
         Z1 c b 0 zm l=1u w=20u ts=50 td=60\nZ2 c b 0 zh l=1u w=20u temp=50 off\n\
         Z3 c b 0 zp m=2\nR1 c b 1\nR2 b 0 1",
    );
    let kind = |name: &str| deck.spec(name).model.as_ref().unwrap().kind.clone();
    assert_eq!(["z1", "z2", "z3"].map(kind), ["nmf", "nhfet", "phfet"]);
    assert_eq!(show(&deck.spec("z1").params), "l=0.000001 w=0.00002 ts=50 td=60");
    assert_eq!(show(&deck.spec("z2").params), "l=0.000001 w=0.00002 temp=50 off=1");
}

#[test]
fn a_parameter_of_another_mesfet_or_hfet_has_no_effect() {
    let codes = |card: &str| -> Vec<_> {
        let text = format!("title\nZ1 c b 0 z\nR1 c b 1\nR2 b 0 1\n.model z {card}\n");
        let loaded = crate::load("main.cir".into(), text, &[]);
        assert!(loaded.deck.is_some(), "{card}");
        loaded.diagnostics.iter().map(|diagnostic| diagnostic.code).collect()
    };
    for card in [
        "nmf level=4 beta=1",
        "nmf level=2 nmax=1e16",
        "nmf level=3 nd=1e23",
        "nhfet level=5 a1=1",
        "nhfet level=5 gatemod=1 js1d=1",
    ] {
        assert_eq!(codes(card), ["W0601"], "{card}");
    }
    assert!(codes("nmf level=3 beta=1m").is_empty());
}

#[test]
fn power_transistors_have_three_nodes_or_five() {
    let deck = clean(
        ".model a vdmos nchan vto=3\n.model b vdmos(kp=2 pchan vto=-3)\n.model c vdmosp\n\
         .model e vdmos\nM1 d g s a m=2 off\nM2 d g s b ic=(1,2)\nM3 d g s c\nM4 d g s e temp=50\n\
         M5 d g s j k a thermal\nR1 d g 1\nR2 s g 1\nR3 j k 1\nR4 g 0 1\nR5 j 0 1",
    );
    let kind = |name: &str| deck.spec(name).model.as_ref().unwrap().kind.clone();
    assert_eq!(["m1", "m2", "m3", "m4"].map(kind), ["vdmosn", "vdmosp", "vdmosp", "vdmosn"]);
    assert_eq!(show(&deck.spec("m2").model.as_ref().unwrap().params), "kp=2 vto=-3");
    assert_eq!(deck.terminals("m1"), ["d", "g", "s"]);
    assert_eq!(show(&deck.spec("m1").params), "m=2 off=1");
    assert_eq!(deck.terminals("m5"), ["d", "g", "s", "j", "k"]);
    assert_eq!(show(&deck.spec("m5").params), "thermal=1");
}

#[test]
fn a_bipolar_transistor_can_have_a_node_for_its_temperature() {
    let deck = clean(
        ".model qv npn(level=9 rth=100)\nQ1 c b 0 s t qv 2\nQ2 c b 0 s qv\nQ3 c b 0 qv\n\
         R1 c b 1\nR2 s t 1\nR3 b 0 1\nR4 s 0 1",
    );
    assert_eq!(deck.terminals("q1"), ["c", "b", "0", "s", "t"]);
    assert_eq!(show(&deck.spec("q1").params), "area=2");
    assert_eq!(deck.terminals("q2"), ["c", "b", "0", "s"]);
    assert_eq!(deck.terminals("q3"), ["c", "b", "0"]);
}

#[test]
fn a_node_may_share_the_name_of_a_model() {
    let deck = clean(".model sub d\n.model q npn\nQ1 c b 0 sub q\nR1 c b 1\nR2 sub b 1");
    assert_eq!(deck.terminals("q1"), ["c", "b", "0", "sub"]);
}

#[test]
fn elements_share_one_model_card() {
    let deck = clean(".model dm d\nD1 a 0 dm\nD2 a 0 dm");
    let card = |name: &str| deck.spec(name).model.clone().unwrap();
    assert!(std::sync::Arc::ptr_eq(&card("d1"), &card("d2")));
}

#[test]
fn a_resistance_can_depend_on_the_circuit() {
    let deck = clean(
        ".func f(x) {1+v(x0)*x}\nV1 x0 0 2\nR1 x0 b {f(3)*1k} tc=0.1\nR2 b 0 r='1k*v(b)' m=2\n\
         R3 b 0 {2k}",
    );
    let ElementKind::BehavioralCurrent(expr) = &deck.spec("r1").kind else { panic!() };
    // 1 V over 7 kiloohms.
    let (current, _) = run(&**expr, &[(deck.node("x0"), 2.0), (deck.node("b"), 1.0)]);
    assert!((current * 7e3 - 1.0).abs() < 1e-12, "{current}");
    assert_eq!(show(&deck.spec("r1").params), "tc1=0.1 reciproctc=1");
    assert_eq!(show(&deck.spec("r2").params), "m=2 reciproctc=1");
    assert!(matches!(deck.spec("r3").kind, ElementKind::Resistor { value: Some(2000.0) }));
}

#[test]
fn every_noise_source_has_its_own_values() {
    let deck = clean("V1 a 0 trnoise(1 1n 1 1)\nV2 b 0 trnoise(1 1n 1 1)\nR1 a b 1\n.tran 1n 1u");
    let waveform = |name: &str| match &deck.spec(name).kind {
        ElementKind::VoltageSource(spec) => spec.waveform.clone(),
        other => panic!("{other:?}"),
    };
    assert!(matches!(waveform("v1"), Some(Waveform::Random { .. })));
    assert_ne!(waveform("v1"), waveform("v2"));
}

#[test]
fn numbers_are_found_as_the_netlist_gives_them() {
    let text = "t\nV1 d 0 pulse(0 1 2n)\nX1 d s\n.subckt s d\nM1 d d 0 0 n\n\
                .model n nmos(vto=0.7 kp=1u)\n.ends\n.op\n.end\n";
    let deck = crate::load("t.cir".into(), text.to_owned(), &[]).deck.unwrap();
    let card = deck.cards.keys().next().unwrap();
    assert_eq!(deck.written(card, "vto"), Some(vec![0.7]));
    assert_eq!(deck.written(card, "gamma"), None);
    assert_eq!(deck.written("v1", "pulse"), Some(vec![0.0, 1.0, 2e-9]));
    assert_eq!(deck.written("v2", "pulse"), None);
}

#[test]
fn a_model_has_no_effect_beside_an_expression() {
    for element in ["R1 a 0 m r={1k*(1+v(a))}", "R1 a 0 {1k*(1+v(a))} m"] {
        let netlist = format!("V1 a 0 1\n{element} w=1u l=2u\n.model m r rsh=5 tc1=1");
        let compiled = compile(&netlist);
        assert_eq!(compiled.problems(), [("W0601", "m".to_owned())], "{element}");
        assert_eq!(compiled.evaluate("r1", &[(compiled.node("a"), 1.0)]).0, 5e-4);
    }
}
