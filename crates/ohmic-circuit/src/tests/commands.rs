use std::num::NonZeroU32;

use ohmic_device::{
    AnalysisSpec, BalanceRequest, Channel, Chart, ConversionRequest, DcSweep, Drive,
    FrequencySweep, GateChargeModel, Integration, PeriodicNoiseRequest, PeriodicRequest, Places,
    PortSpec, Probe, PullRequest, PulledPort, Reference, Reflection, SecondTone, Spread,
    SweepScale, Tone, ToneNoiseRequest, Window,
};

use super::files::Folder;
use super::*;
use crate::DeviceQuantity;

const CIRCUIT: &str = "V1 in 0 1\nR1 in out 1\nC1 out 0 1\n";

fn requests(text: &str) -> command::Requests {
    clean(&format!("{CIRCUIT}{text}")).elaborator.requests
}

#[test]
fn analyses_in_order() {
    let deck = clean(&format!(
        "{CIRCUIT}.param f=1k\n.op\n.dc V1 0 5 0.5 temp 100 -40 -20\n.tran 1n 1u\n\
         .tran 1n 1u 0.5u 2n UIC\n.ac dec 10 1 {{f*1k}}\n.ac lin 1 0 0\n.noise v(out,in) v1 oct 3 1 10 2"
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
                summary: NonZeroU32::new(2),
            },
        ]
    );
}

#[test]
fn small_signal_analyses() {
    let deck = clean(&format!(
        "{CIRCUIT}V2 out 0 1 portnum 2 z0 75\nV3 x 0 z0=10 portnum=1\n.tf v(out,in) V1\n\
         .tf i(v2) v1\n.sens i(V1)\n.sens v(out) ac oct 3 1 10\n.pz in 0 out in cur zer\n\
         .pz in 0 out 0 VOL PZ\n.sp dec 5 1 100 1\n.sp lin 1 1 1\n\
         .print sp S_2_1 db(S_2_1)\n.print pz pole(1)"
    ));
    let sweep = |scale, points, start, stop| FrequencySweep { scale, points, start, stop };
    let [out, inside] = [deck.node("out"), deck.node("in")];
    let ground = Unknown::GROUND;
    let poles = |output, drive, poles| AnalysisSpec::PoleZero {
        input: [inside, ground],
        output,
        drive,
        poles,
        zeros: true,
    };
    let source = || "v1".to_owned();
    let requests = &deck.elaborator.requests;
    assert_eq!(
        requests.analyses,
        [
            AnalysisSpec::TransferFunction {
                output: Probe::Voltage([out, inside]),
                source: source()
            },
            AnalysisSpec::TransferFunction {
                output: Probe::Current(deck.branch("v2")),
                source: source()
            },
            AnalysisSpec::Sensitivity { output: Probe::Current(deck.branch("v1")), sweep: None },
            AnalysisSpec::Sensitivity {
                output: Probe::Voltage([out, ground]),
                sweep: Some(sweep(SweepScale::Octave, 3, 1.0, 10.0)),
            },
            poles([out, inside], Drive::Current, false),
            poles([out, ground], Drive::Voltage, true),
            AnalysisSpec::Scattering {
                sweep: sweep(SweepScale::Decade, 5, 1.0, 100.0),
                noise: true
            },
            AnalysisSpec::Scattering {
                sweep: sweep(SweepScale::Linear, 1, 1.0, 1.0),
                noise: false
            },
        ]
    );
    let saves: Vec<_> = requests.saves.iter().map(|s| (s.analysis, s.signal.as_str())).collect();
    let expected = [(Some("sp"), "s_2_1"), (Some("sp"), "db(s_2_1)"), (Some("pz"), "pole(1)")];
    assert_eq!(saves, expected);
    let port = |name: &str| match &deck.spec(name).kind {
        ohmic_device::ElementKind::VoltageSource(source) => source.port,
        other => panic!("{other:?}"),
    };
    assert_eq!(port("v1"), None);
    assert_eq!(
        port("v2"),
        Some(PortSpec { number: 2, impedance: 75.0, power: 0.0, frequency: 1e9 })
    );
    assert_eq!(
        port("v3"),
        Some(PortSpec { number: 1, impedance: 10.0, power: 0.0, frequency: 1e9 })
    );
}

#[test]
fn options() {
    let deck = clean(&format!(
        "{CIRCUIT}.param tol=1e-4\n.options reltol={{tol}} abstol=1p method=GEAR maxord=1 itl1=500\n\
         .option tnom=25 temp=40 moscharge=conserving\n.temp 85"
    ));
    let options = deck.elaborator.options;
    assert_eq!((options.reltol, options.abstol, options.itl1), (1e-4, 1e-12, 500));
    assert_eq!((options.method, options.max_order), (Integration::Gear, 1));
    assert_eq!(options.gate_charge, GateChargeModel::Conserving);
    assert!((options.temperature - 358.15).abs() < 1e-9);
    assert!((options.nominal_temperature - 298.15).abs() < 1e-9);
}

#[test]
fn initial_voltages() {
    let deck = clean(
        ".subckt s a\nR1 a b 1\nR2 b c 1\nR3 c 0 1\n.ic v(b)=3\n.ends\nX1 n s\nR0 n 0 1\n\
         .ic v(n)={1+1} V(x1.c)=4\n.nodeset v(n)=5",
    );
    let [n, b, c] = ["n", "x1.b", "x1.c"].map(|name| deck.node(name));
    let requests = deck.elaborator.requests;
    assert_eq!(requests.initial_conditions, [(b, 3.0), (n, 2.0), (c, 4.0)]);
    assert_eq!(requests.nodesets, [(n, 5.0)]);
}

#[test]
fn saved_variables() {
    let found = requests(
        ".save V(out) i(V1)\n.print tran v(OUT) v(in,out) v1#branch in\n.plot ac vdb(out) mag(v(in))\n\
         .tran 1 2\n.ac lin 1 1 1",
    );
    let saves: Vec<_> = found.saves.iter().map(|s| (s.analysis, s.signal.as_str())).collect();
    let expected = [
        (None, "v(out)"),
        (None, "i(v1)"),
        (Some("tran"), "v(out)"),
        (Some("tran"), "v(in,out)"),
        (Some("tran"), "i(v1)"),
        (Some("tran"), "v(in)"),
        (Some("ac"), "vdb(out)"),
        (Some("ac"), "mag(v(in))"),
    ];
    assert_eq!(saves, expected);
    assert_eq!(requests(".save all").saves, [Save { analysis: None, signal: "all".to_owned() }]);
    let noise =
        requests(".noise v(out) v1 dec 1 1 10\n.print noise onoise_spectrum\n.save inoise_total");
    assert_eq!(noise.saves[0].signal, "onoise_spectrum");
    assert_eq!(noise.saves[1].signal, "inoise_total");
}

#[test]
fn outputs_that_must_be_computed() {
    let found = requests(
        ".tran 1 2\n.save @r1[i] @r.x1.r2[P] all\n.print tran v(in)-v(OUT) @r1[i]\n\
         .four 1k {2 * v(in)}",
    );
    let names: Vec<_> = found.derived.iter().map(|output| output.name.as_str()).collect();
    assert_eq!(names, ["@r1[i]", "@r.x1.r2[p]", "v(in)-v(out)", "2*v(in)"]);
    let saves: Vec<_> = found.saves.iter().map(|save| save.signal.as_str()).collect();
    assert_eq!(saves, ["@r1[i]", "@r.x1.r2[p]", "all", "v(in)-v(out)", "@r1[i]"]);
    assert_eq!(found.fourier[0].signals, ["2*v(in)"]);
    let [DeviceQuantity { device, quantity }] = found.derived[1].value.quantities() else {
        panic!()
    };
    assert_eq!((device.as_str(), quantity.as_str()), ("x1.r2", "p"));
}

#[test]
fn fourier_statements() {
    let found = requests(".tran 1u 1m\n.param f=1k\n.four {2*f} v(out) i(v1)\n.FOUR 50 v(in,out)");
    let requests: Vec<_> =
        found.fourier.iter().map(|four| (four.frequency, four.signals.clone())).collect();
    let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
    assert_eq!(requests, [(2e3, names(&["v(out)", "i(v1)"])), (50.0, names(&["v(in,out)"]))]);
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
        let target = StepTarget::Parameter("r".to_owned());
        assert_eq!(steps(text), [Step { target, values: expected }], "{text}");
    }
    let decades = steps("dec param r 1 100 2");
    let expected = [1.0, 10f64.sqrt(), 10.0, 1000f64.sqrt(), 100.0];
    assert_eq!(decades[0].values.len(), 5);
    for (value, expected) in decades[0].values.iter().zip(expected) {
        assert!((value / expected - 1.0).abs() < 1e-14, "{value} {expected}");
    }
    assert_eq!(steps("param r oct 1 8 1")[0].values.len(), 4);
}

#[test]
fn steps_of_elements_and_temperature() {
    let body = "V1 in 0 1\nI1 0 a 1\nX1 in a sub\nC1 a 0 1n\nL1 a 0 1u\n.subckt sub a b\nR1 a b 1k\n.ends\n";
    let device =
        |instance: &str, parameter| StepTarget::Device { instance: instance.to_owned(), parameter };
    for (text, target, count) in [
        ("V1 0 5 1", device("v1", "dc"), 6),
        ("i1 list 1m 2m", device("i1", "dc"), 2),
        ("dec x1.R1 1 100 1", device("x1.r1", "r"), 3),
        ("C1 1n 3n 1n", device("c1", "c"), 3),
        ("oct L1 1u 8u 1", device("l1", "l"), 4),
        ("temp -55 125 90", StepTarget::Parameter("temper".to_owned()), 3),
    ] {
        let steps = clean(&format!("{body}.step {text}")).elaborator.requests.steps;
        assert_eq!((&steps[0].target, steps[0].values.len()), (&target, count), "{text}");
    }
}

#[test]
fn an_override_sets_the_temperature() {
    let body = "R1 a 0 {temper}\n.temp 50\n.param t={2*temper}";
    let deck = compile_with(body, &[("TEMPER", 85.0)]);
    assert!(deck.diagnostics.is_empty(), "{:?}", deck.diagnostics);
    assert_eq!((deck.ohms("r1"), deck.parameters["t"]), (85.0, 170.0));
    assert_eq!(deck.elaborator.options.temperature, 85.0 + CELSIUS);
    assert_eq!(deck.parameters["temper"], 85.0);
    let cold = compile_with(body, &[("temper", -300.0)]);
    assert_eq!(cold.diagnostics[0].code, "E0605");
}

#[test]
fn periodic_analyses() {
    let deck = clean(&format!(
        "{CIRCUIT}.pss 1k 5m out 64 6\n.pss {{2*500}} 0 v1#branch 100 2 9 1e-5 UIC\n\
         .hb 1meg 5\n.hb 1meg 5 32 20 osc=out\n.hb 1k 3 f2=1.5k\n\
         .hb 1k 3 f2=1.5k harmonics2=7 order=4\n.print pss v(out)\n.print hb v(out)"
    ));
    let out = Probe::Voltage([deck.node("out"), Unknown::GROUND]);
    let shooting = PeriodicRequest {
        frequency: 1e3,
        settle: 5e-3,
        observed: out,
        points: 64,
        harmonics: 5,
        iterations: 50,
        tolerance: 1e-3,
        uic: false,
    };
    let current = deck.elaborator.elements["v1"].branch.unwrap();
    let tone = |frequency, harmonics| Tone { frequency, harmonics };
    let balance = |tones: &[Tone], order| BalanceRequest {
        tones: tones.to_vec(),
        order,
        points: None,
        iterations: 50,
        oscillator: None,
    };
    let expected = [
        AnalysisSpec::PeriodicSteadyState(shooting.clone()),
        AnalysisSpec::PeriodicSteadyState(PeriodicRequest {
            settle: 0.0,
            observed: Probe::Current(current),
            points: 100,
            harmonics: 1,
            iterations: 9,
            tolerance: 1e-5,
            uic: true,
            ..shooting
        }),
        AnalysisSpec::HarmonicBalance(balance(&[tone(1e6, 5)], 5)),
        AnalysisSpec::HarmonicBalance(BalanceRequest {
            points: Some(32),
            iterations: 20,
            oscillator: Some(out),
            ..balance(&[tone(1e6, 5)], 5)
        }),
        AnalysisSpec::HarmonicBalance(balance(&[tone(1e3, 3), tone(1.5e3, 3)], 3)),
        AnalysisSpec::HarmonicBalance(balance(&[tone(1e3, 3), tone(1.5e3, 7)], 4)),
    ];
    assert_eq!(deck.elaborator.requests.analyses, expected);
}

#[test]
fn periodic_noise() {
    let deck = clean(&format!(
        "{CIRCUIT}.pnoise v(out) V1 dec 10 1 1k fund=1meg\n\
         .pnoise v(out,in) v1 lin 3 1 3 fund=1k settle=2m points=64 iterations=9\n\
         + tolerance=1e-5 harmonic=2 input=-1 uic\n\
         .pnoise v(out) oct 2 1 8 fund=1k osc=in\n\
         .print pnoise onoise_spectrum onoise_r1 phase_noise"
    ));
    let [out, input] = ["out", "in"].map(|name| deck.node(name));
    let steady = |frequency, output| PeriodicRequest {
        frequency,
        settle: 0.0,
        observed: Probe::Voltage(output),
        points: 200,
        harmonics: 1,
        iterations: 50,
        tolerance: 1e-3,
        uic: false,
    };
    let sweep = |scale, points, start, stop| FrequencySweep { scale, points, start, stop };
    let expected = [
        PeriodicNoiseRequest {
            output: [out, Unknown::GROUND],
            source: Some("v1".to_owned()),
            sweep: sweep(SweepScale::Decade, 10, 1.0, 1e3),
            harmonic: 0,
            input_harmonic: 0,
            oscillator: false,
            steady: steady(1e6, [out, Unknown::GROUND]),
        },
        PeriodicNoiseRequest {
            output: [out, input],
            source: Some("v1".to_owned()),
            sweep: sweep(SweepScale::Linear, 3, 1.0, 3.0),
            harmonic: 2,
            input_harmonic: -1,
            oscillator: false,
            steady: PeriodicRequest {
                settle: 2e-3,
                points: 64,
                harmonics: 2,
                iterations: 9,
                tolerance: 1e-5,
                uic: true,
                ..steady(1e3, [out, input])
            },
        },
        PeriodicNoiseRequest {
            output: [out, Unknown::GROUND],
            source: None,
            sweep: sweep(SweepScale::Octave, 2, 1.0, 8.0),
            harmonic: 1,
            input_harmonic: 1,
            oscillator: true,
            steady: steady(1e3, [input, Unknown::GROUND]),
        },
    ];
    assert_eq!(deck.elaborator.requests.analyses, expected.map(AnalysisSpec::PeriodicNoise));
}

#[test]
fn periodic_noise_refuses_what_does_not_fit() {
    for (rest, code, marked) in [
        ("v(out) dec 10 1 1k", code::BAD_COMMAND, ".pnoise"),
        ("v(out) dec 10 1 1k 5 fund=1k", code::BAD_COMMAND, ".pnoise"),
        ("v(out) dec 10 1 1k fund=1k gain=2", code::BAD_COMMAND, ".pnoise"),
        ("v(out) dec 10 1 1k fund=1k fund=2k", code::BAD_COMMAND, "fund"),
        ("v(out) R1 dec 10 1 1k fund=1k", code::BAD_REFERENCE, "R1"),
        ("v(out) dec 10 1 1k fund=-1", code::BAD_VALUE, "-1"),
        ("v(out) dec 10 1 1k fund=1k settle=-1", code::BAD_VALUE, "-1"),
        ("v(out) dec 10 1 1k fund=1k input=1", code::BAD_VALUE, ".pnoise"),
        ("v(out) V1 dec 10 1 1k fund=1k input=1.5", code::BAD_VALUE, "1.5"),
        ("v(out) V1 dec 10 1 1k fund=1k osc=out", code::BAD_VALUE, ".pnoise"),
        ("v(out) dec 10 1 1k fund=1k osc=out harmonic=0", code::BAD_VALUE, ".pnoise"),
    ] {
        let found = problems(&format!("{CIRCUIT}.pnoise {rest}"));
        assert_eq!(found, [(code, marked.to_owned())], "{rest}");
    }
}

/// A second tone makes it noise around the solution of harmonic balance.
#[test]
fn noise_with_two_tones_is_read() {
    let deck = clean(&format!(
        "{CIRCUIT}.pnoise v(out) V1 dec 10 1 1k fund=1meg f2=1.1meg harmonics=5 harmonics2=3\n\
         + order=6 points=64 iterations=9 harmonic=-1 harmonic2=1 input2=1\n\
         .pnoise v(out) lin 2 1 2 fund=1k f2=3.3k harmonics=4"
    ));
    let output = [deck.node("out"), Unknown::GROUND];
    let tone = |frequency, harmonics| Tone { frequency, harmonics };
    let expected = [
        ToneNoiseRequest {
            output,
            source: Some("v1".to_owned()),
            sweep: FrequencySweep { scale: SweepScale::Decade, points: 10, start: 1.0, stop: 1e3 },
            product: [-1, 1],
            input_product: [0, 1],
            steady: BalanceRequest {
                tones: vec![tone(1e6, 5), tone(1.1e6, 3)],
                order: 6,
                points: Some(64),
                iterations: 9,
                oscillator: None,
            },
        },
        ToneNoiseRequest {
            output,
            source: None,
            sweep: FrequencySweep { scale: SweepScale::Linear, points: 2, start: 1.0, stop: 2.0 },
            product: [0, 0],
            input_product: [0, 0],
            steady: BalanceRequest {
                tones: vec![tone(1e3, 4), tone(3.3e3, 4)],
                order: 4,
                points: None,
                iterations: 50,
                oscillator: None,
            },
        },
    ];
    assert_eq!(deck.elaborator.requests.analyses, expected.map(AnalysisSpec::ToneNoise));
}

#[test]
fn noise_with_two_tones_refuses_what_does_not_fit() {
    for (rest, code, marked) in [
        ("f2=2k", code::BAD_COMMAND, ".pnoise"),
        ("f2=2k harmonics=3 settle=1m", code::BAD_VALUE, "1m"),
        ("f2=2k harmonics=3 osc=out", code::BAD_VALUE, ".pnoise"),
        ("f2=2k harmonics=3 uic", code::BAD_VALUE, ".pnoise"),
        ("f2=2k harmonics=3 harmonic=4", code::BAD_VALUE, ".pnoise"),
        ("f2=2k harmonics=3 harmonic=2 harmonic2=2", code::BAD_VALUE, ".pnoise"),
        ("f2=2k harmonics=3 input=1", code::BAD_VALUE, ".pnoise"),
        ("harmonics2=3", code::BAD_COMMAND, ".pnoise"),
        ("harmonics=3 order=3", code::BAD_COMMAND, ".pnoise"),
        ("harmonics=3 settle=1m", code::BAD_VALUE, "1m"),
        ("harmonics=3 harmonic=4", code::BAD_VALUE, ".pnoise"),
        ("harmonics=3 osc=out harmonic=0", code::BAD_VALUE, ".pnoise"),
    ] {
        let found = problems(&format!("{CIRCUIT}.pnoise v(out) dec 10 1 1k fund=1.1k {rest}"));
        assert_eq!(found, [(code, marked.to_owned())], "{rest}");
    }
}

#[test]
fn noise_by_harmonic_balance_takes_one_tone_and_oscillators() {
    let text = ".pnoise v(out) lin 1 1 1 fund=1k harmonics=5\n\
                .pnoise v(out) lin 1 1 1 fund=1k harmonics=5 osc=out\n\
                .pnoise v(out) lin 1 1 1 fund=1k harmonics=5 osc=out harmonic=2\n";
    let deck = compile(&format!("{CIRCUIT}{text}"));
    let found = deck.elaborator.requests.analyses.iter().map(|spec| match spec {
        AnalysisSpec::ToneNoise(request) => {
            let steady = &request.steady;
            (steady.tones.len(), request.product, steady.oscillator.is_some())
        }
        other => panic!("{other:?}"),
    });
    assert_eq!(
        found.collect::<Vec<_>>(),
        [(1, [0, 0], false), (1, [1, 0], true), (1, [2, 0], true)]
    );
}

const SIGNAL: &str = "V1 in 0 vmrf(freq=1g rate=20meg filter=rcos filcoef=0.25)\n\
                      R1 in out 1\nR2 out 0 1\n";

#[test]
fn small_signals_around_a_state_are_read() {
    let deck = clean(&format!(
        "{CIRCUIT}I9 0 out 0\n.pac dec 10 1 1k fund=1meg harmonics=5\n\
         .pxf v(out,in) lin 2 1 2 fund=1k f2=3.3k harmonics=4 harmonics2=3 order=5 points=64\n\
         + iterations=9 harmonic=-1 input2=1\n\
         .print pac v(out)\n.print pxf tf_v1"
    ));
    let tone = |frequency, harmonics| Tone { frequency, harmonics };
    let steady = |tones, order, points, iterations| BalanceRequest {
        tones,
        order,
        points,
        iterations,
        oscillator: None,
    };
    let analyses = &deck.elaborator.requests.analyses;
    let [AnalysisSpec::PeriodicAc(response), AnalysisSpec::PeriodicTransfer(transfer)] =
        &analyses[..]
    else {
        panic!("{analyses:?}")
    };
    assert_eq!(
        *response,
        ConversionRequest {
            sweep: FrequencySweep { scale: SweepScale::Decade, points: 10, start: 1.0, stop: 1e3 },
            product: [0, 0],
            input: [0, 0],
            steady: steady(vec![tone(1e6, 5)], 5, None, 50),
        }
    );
    assert_eq!(transfer.output, [deck.node("out"), deck.node("in")]);
    assert_eq!(transfer.sources, ["v1", "i9"]);
    // An output below zero is allowed, and the input is apart as soon as one part of it is given.
    let conversion = &transfer.conversion;
    assert_eq!((conversion.product, conversion.input), ([-1, 0], [0, 1]));
    assert_eq!(conversion.steady, steady(vec![tone(1e3, 4), tone(3.3e3, 3)], 5, Some(64), 9));
}

#[test]
fn small_signals_around_a_state_refuse_what_does_not_fit() {
    for (rest, code, marked) in [
        ("fund=1k", code::BAD_COMMAND, ".pac"),
        ("harmonics=3", code::BAD_COMMAND, ".pac"),
        ("V1 fund=1k harmonics=3", code::BAD_COMMAND, ".pac"),
        ("fund=1k harmonics=3 gain=2", code::BAD_COMMAND, ".pac"),
        ("fund=1k harmonics=3 input2=1", code::BAD_COMMAND, ".pac"),
        ("fund=1k harmonics=3 input=4", code::BAD_VALUE, ".pac"),
        ("fund=1k harmonics=3 osc=out", code::BAD_VALUE, ".pac"),
        ("fund=1k harmonics=3 settle=1m", code::BAD_VALUE, "1m"),
    ] {
        let found = problems(&format!("{CIRCUIT}.pac dec 10 1 1k {rest}"));
        assert_eq!(found, [(code, marked.to_owned())], "{rest}");
    }
    let found = problems(&format!("{CIRCUIT}.pxf dec 10 1 1k fund=1k harmonics=3"));
    assert_eq!(found, [(code::BAD_COMMAND, ".pxf".to_owned())]);
}

#[test]
fn an_envelope_analysis_is_read() {
    let deck = clean(&format!(
        "{SIGNAL}.env tones=1g nharms=5 env_step=10n env_stop=1u\n\
         .env tones=1g 0.9g nharms=5 3 intmodmax=6 env_step=20n env_stop=2u points=64\n\
         + iterations=9 harmonic=1 harmonic2=-1 from=0.5u window=rect out=(out,in) load=1\n\
         + channel=10meg spacing=15meg ref=in rate=10meg\n\
         .env tones=1g nharms=5 env_step=10n env_stop=1u out=out\n\
         .print env v(out)"
    ));
    let [plain, full, short] = deck.elaborator.requests.analyses.as_slice() else { panic!() };
    let [
        AnalysisSpec::Envelope(plain),
        AnalysisSpec::Envelope(full),
        AnalysisSpec::Envelope(short),
    ] = [plain, full, short]
    else {
        panic!()
    };
    let tone = |frequency, harmonics| Tone { frequency, harmonics };
    assert_eq!((plain.step, plain.stop, plain.from), (1e-8, 1e-6, 0.0));
    assert_eq!((plain.product, plain.window), ([1, 0], Window::Hann));
    assert_eq!(plain.steady.tones, [tone(1e9, 5)]);
    assert!(plain.output.is_none());

    assert_eq!(full.steady.tones, [tone(1e9, 5), tone(0.9e9, 3)]);
    assert_eq!((full.steady.order, full.steady.points, full.steady.iterations), (6, Some(64), 9));
    assert_eq!((full.product, full.from), ([1, -1], 0.5e-6));
    assert_eq!(full.window, Window::Rectangular);
    let output = full.output.as_ref().unwrap();
    let [out, inside] = [deck.node("out"), deck.node("in")];
    assert_eq!((output.nodes, output.load), ([out, inside], 1.0));
    assert_eq!(output.channel, Some(Channel { width: 1e7, spacing: 1.5e7 }));
    let reference = Reference::Voltage { nodes: [inside, Unknown::GROUND], symbol: 1e-7 };
    assert_eq!(output.reference, Some(reference));

    // The only modulated source gives the reference and the width: 10 million symbols of two bits.
    let output = short.output.as_ref().unwrap();
    let Some(Reference::Source(signal)) = &output.reference else { panic!() };
    assert_eq!((output.load, signal.symbol), (50.0, 1e-7));
    let channel = output.channel.unwrap();
    assert!((channel.width - 1.25e7).abs() < 1.0 && channel.spacing == channel.width);
}

#[test]
fn an_envelope_analysis_refuses_what_does_not_fit() {
    let good = "tones=1g nharms=5 env_step=10n env_stop=1u";
    for (rest, code, marked) in [
        (String::new(), code::BAD_COMMAND, ".env"),
        ("1g nharms=5 env_step=10n env_stop=1u".to_owned(), code::BAD_COMMAND, ".env"),
        ("tones=1g nharms=5 env_step=10n".to_owned(), code::BAD_COMMAND, ".env"),
        ("tones=1g nharms=5 3 env_step=10n env_stop=1u".to_owned(), code::BAD_COMMAND, ".env"),
        (format!("{good} intmodmax=4"), code::BAD_COMMAND, ".env"),
        (format!("{good} window=blackman"), code::BAD_COMMAND, ".env"),
        (format!("{good} colour=1"), code::BAD_COMMAND, ".env"),
        (format!("{good} out=out signal=R1"), code::BAD_REFERENCE, "R1"),
        (format!("{good} harmonic=6"), code::BAD_VALUE, ".env"),
        (format!("{good} harmonic=-1"), code::BAD_VALUE, ".env"),
        (format!("{good} load=50"), code::BAD_VALUE, ".env"),
        (format!("{good} out=out ref=in"), code::BAD_VALUE, ".env"),
        (format!("{good} out=out ref=in rate=1meg signal=V1"), code::BAD_VALUE, ".env"),
        (format!("{good} from=0.99u"), code::BAD_VALUE, ".env"),
        (format!("{good} out=out channel=50meg"), code::BAD_VALUE, ".env"),
        ("tones=1g nharms=5 env_step=0.5n env_stop=1u".to_owned(), code::BAD_VALUE, ".env"),
        ("tones=1g nharms=5 env_step=2u env_stop=1u".to_owned(), code::BAD_VALUE, ".env"),
    ] {
        let found = problems(&format!("{SIGNAL}.env {rest}"));
        assert_eq!(found, [(code, marked.to_owned())], "{rest}");
    }
}

#[test]
fn a_steady_state_needs_sources_that_repeat() {
    for statement in [".hb 1g 3", ".pss 1g 0 out 50 3", ".pnoise v(out) dec 1 1 10 fund=1g"] {
        let found = problems(&format!("{SIGNAL}{statement}"));
        let name = statement.split(' ').next().unwrap();
        assert_eq!(found, [(code::UNSUPPORTED_COMMAND, name.to_owned())], "{statement}");
    }
}

/// The formulas of higher orders give energy to a resonator. ngspice does not use them either.
#[test]
fn an_order_above_two_is_two() {
    let compiled = compile(&format!("{CIRCUIT}.options method=gear maxord=5\n.tran 1n 1u"));
    assert_eq!(compiled.problems(), [(code::OPTION_IGNORED, "5".to_owned())]);
    assert_eq!(compiled.elaborator.options.max_order, 2);
    assert_eq!(problems(&format!("{CIRCUIT}.options maxord=7\n.op"))[0].0, code::BAD_VALUE);
}

const PORTS: &str = "V1 in 0 portnum 1 z0 50 pwr 1m freq 1k\nR1 in out 1\nVdd d 0 5\n\
                     R2 d out 1k\nV2 out 0 portnum 2 z0 25\nVgg g 0 1\nR3 g 0 1\n";

#[test]
fn a_load_pull_warns_of_supplies_that_do_not_count() {
    let pull = ".loadpull V2 V1 polar 5 0 0.8 9 0 360 fund=1k";
    let left_out = |more: &str| {
        let compiled = compile(&format!("{PORTS}{more}\n{pull}"));
        let messages =
            compiled.diagnostics.iter().filter(|found| found.code == code::POWER_LEFT_OUT);
        messages.map(|found| found.message.clone()).collect::<Vec<_>>()
    };
    let without =
        ["0 sin(0 1m 1k)", "pulse(-1m 3m 0 1u 1u 249u 1m)", "pwl(0 1m 0.5m -1m 1m 1m) r=0"];
    for source in without {
        assert!(left_out(&format!("I1 0 g {source}")).is_empty(), "{source}");
    }
    for source in ["pulse(-1m 1m 0 1u 1u 200u 1m)", "pwl(0 1m 1m 1m)", "pwl(0 0 0.5m 2m 1m 0) r=0"]
    {
        assert_eq!(left_out(&format!("I1 0 g {source}")).len(), 1, "{source}");
    }
    let found = left_out("I1 0 g 1m\nV3 h 0 dc 2 portnum 3\nR4 h 0 1");
    assert_eq!(found.len(), 1);
    assert!(found[0].ends_with("the direct current of `i1`, `v3` gives"), "{found:?}");
}

#[test]
fn a_load_pull_is_read() {
    let deck = clean(&format!(
        "{PORTS}.loadpull V2 polar 5 0 0.8 9 0 360 fund=1k\n\
         .loadpull V2 V1 rect 3 -0.5 0.5 2 0 0.5 fund=1k harmonics=4 points=32 iterations=9\n\
         + pull=source gamma2=(0.9,-20) gamma3=1 gammah=(1,180) other=(1,30) supply=(vdd) search=0\n\
         .print loadpull pout"
    ));
    let spread = |points, start, stop| Spread { points, start, stop };
    let reflection = |magnitude, degrees| Reflection { magnitude, degrees };
    let simple = PullRequest {
        load: "v2".to_owned(),
        source: None,
        pulled: PulledPort::Load,
        places: Places::Grid {
            chart: Chart::Polar,
            first: spread(5, 0.0, 0.8),
            second: spread(9, 0.0, 360.0),
        },
        frequency: 1e3,
        harmonics: 10,
        second: None,
        points: None,
        iterations: 50,
        at_harmonics: Vec::new(),
        beyond: Reflection::default(),
        at_difference: Reflection::default(),
        tuner: None,
        other: Reflection::default(),
        supplies: vec!["vdd".to_owned(), "vgg".to_owned()],
        search: 1e-3,
    };
    let full = PullRequest {
        source: Some("v1".to_owned()),
        pulled: PulledPort::Source,
        places: Places::Grid {
            chart: Chart::Rectangular,
            first: spread(3, -0.5, 0.5),
            second: spread(2, 0.0, 0.5),
        },
        harmonics: 4,
        points: Some(32),
        iterations: 9,
        at_harmonics: vec![(2, reflection(0.9, -20.0)), (3, reflection(1.0, 0.0))],
        beyond: reflection(1.0, 180.0),
        other: reflection(1.0, 30.0),
        supplies: vec!["vdd".to_owned()],
        search: 0.0,
        ..simple.clone()
    };
    assert_eq!(deck.elaborator.requests.analyses, [simple, full].map(AnalysisSpec::LoadPull));
}

#[test]
fn a_load_pull_refuses_what_does_not_fit() {
    for (rest, code, marked) in [
        ("V2 polar 5 0 0.8 9 0 360", code::BAD_COMMAND, ".loadpull"),
        ("V2 5 0 0.8 9 0 360 fund=1k", code::BAD_COMMAND, ".loadpull"),
        ("V2 polar 5 0 0.8 9 0 fund=1k", code::BAD_COMMAND, ".loadpull"),
        ("polar 5 0 0.8 9 0 360 fund=1k", code::BAD_COMMAND, ".loadpull"),
        ("V2 polar 5 0 0.8 9 0 360 fund=1k gain=2", code::BAD_COMMAND, ".loadpull"),
        ("V2 polar 5 0 0.8 9 0 360 fund=1k gamma1=0", code::BAD_COMMAND, ".loadpull"),
        ("V2 polar 5 0 0.8 9 0 360 fund=1k gamma2=(1,2,3)", code::BAD_COMMAND, ".loadpull"),
        ("V2 polar 5 0 0.8 9 0 360 fund=1k gamma2=1 gamma02=0", code::BAD_COMMAND, ".loadpull"),
        ("V2 polar 5 0 0.8 9 0 360 fund=1k supply=(vdd,Vdd)", code::BAD_COMMAND, "Vdd"),
        ("Vdd polar 5 0 0.8 9 0 360 fund=1k", code::BAD_REFERENCE, "Vdd"),
        ("V2 R1 polar 5 0 0.8 9 0 360 fund=1k", code::BAD_REFERENCE, "R1"),
        ("V2 polar 5 0 0.8 9 0 360 fund=1k supply=V1", code::BAD_REFERENCE, "V1"),
        ("V2 V2 polar 5 0 0.8 9 0 360 fund=1k", code::BAD_VALUE, "V2"),
        ("V2 polar 1 0 0.8 9 0 360 fund=1k", code::BAD_VALUE, "1"),
        ("V2 polar 5 0 1.2 9 0 360 fund=1k", code::BAD_VALUE, ".loadpull"),
        ("V2 V1 polar 5 0 1 9 0 360 fund=1k pull=source", code::BAD_VALUE, ".loadpull"),
        ("V2 polar 5 0 0.8 9 0 360 fund=1k pull=source", code::BAD_VALUE, ".loadpull"),
        ("V2 polar 5 0 0.8 9 0 360 fund=1k other=0.5", code::BAD_VALUE, ".loadpull"),
        ("V2 V1 polar 5 0 0.8 9 0 360 fund=1k other=1", code::BAD_VALUE, ".loadpull"),
        ("V2 polar 200 0 0.8 200 0 360 fund=1k", code::BAD_VALUE, ".loadpull"),
        ("V2 polar 5 0 0.8 9 0 360 fund=1k gamma2=1.5", code::BAD_VALUE, "1.5"),
        ("V2 polar 5 0 0.8 9 0 360 fund=1k harmonics=3 gamma4=1", code::BAD_VALUE, ".loadpull"),
        ("V2 polar 5 0 0.8 9 0 360 fund=1k search=1", code::BAD_VALUE, "1"),
        ("V2 polar 5 0 0.8 9 0 360 fund=-1", code::BAD_VALUE, "-1"),
        ("V2 polar 5 0 0.8 9 0 360 fund=1k gamma0=0.5", code::BAD_VALUE, ".loadpull"),
        ("V2 polar 5 0 0.8 9 0 360 fund=1k order=5", code::BAD_VALUE, ".loadpull"),
        ("V2 polar 5 0 0.8 9 0 360 fund=1k f2=1.1k order=2", code::BAD_VALUE, ".loadpull"),
        ("V2 polar 5 0 0.8 9 0 360 fund=1k f2=1.1k harmonics2=1", code::BAD_VALUE, ".loadpull"),
        ("V2 polar 5 0 0.8 9 0 360 fund=1k f2=1.1k level2=0", code::BAD_VALUE, ".loadpull"),
        ("V2 V1 polar 5 0 0.8 9 0 360 fund=1k f2=1.1k level2=300", code::BAD_VALUE, "300"),
        ("V2 polar 5 0 0.8 9 0 360 fund=1k files=a.s1p", code::BAD_VALUE, ".loadpull"),
        ("V2 fund=1k", code::BAD_COMMAND, ".loadpull"),
        ("V2 fund=1k files=nothing.s1p", code::UNREADABLE, "nothing.s1p"),
    ] {
        let found = problems(&format!("{PORTS}.loadpull {rest}"));
        assert_eq!(found, [(code, marked.to_owned())], "{rest}");
    }
}

#[test]
fn a_load_pull_with_two_tones_and_files_is_read() {
    let folder = Folder::new(&[
        ("Low.s1p", "# kHz S RI R 25\n0.5 0.5 0\n1.5 0.25 0\n"),
        ("a/all.s1p", "# kHz S RI R 25\n0.01 0 1\n11 0 1\n"),
        ("loud.s1p", "# kHz S RI R 25\n1 2 0\n"),
    ]);
    let read = |statement: &str| {
        let text = format!("title\n{PORTS}.loadpull V2 V1 {statement}\n.end\n");
        let loaded = load(folder.path().join("main.cir"), text, &[]);
        let codes: Vec<_> = loaded.diagnostics.iter().map(|found| found.code).collect();
        let analyses = loaded.deck.map(|deck| deck.analyses).unwrap_or_default();
        (codes, analyses.into_iter().next())
    };
    let (codes, found) = read(
        "polar 2 0 0.8 4 0 270 fund=1k f2=1.1k level2=20 harmonics=5 harmonics2=4 order=6 \
         gamma0=(1,90) tuner=\"a/all.s1p\" points=8",
    );
    assert_eq!(codes, [code::MORE_POINTS]);
    let Some(AnalysisSpec::LoadPull(found)) = found else { panic!("{found:?}") };
    let second = SecondTone { frequency: 1.1e3, harmonics: 4, order: 6, level: 10.0 };
    assert_eq!((found.second, found.points), (Some(second), Some(11)));
    assert_eq!(found.at_difference, Reflection { magnitude: 1.0, degrees: 90.0 });
    let value = found.tuner.unwrap().reflection(2e3).unwrap();
    assert!((value.norm() - 1.0).abs() < 1e-12);

    // The names of files in words are in lower case, and the ends of a file are told.
    let (codes, found) = read("files=(low.s1p,\"a/all.s1p\") fund=1k");
    assert_eq!(codes, [code::TUNER_ENDS]);
    let Some(AnalysisSpec::LoadPull(found)) = found else { panic!("{found:?}") };
    let Places::Measured(files) = found.places else { panic!() };
    assert_eq!(files[0].reflection(1e3).unwrap().re, 0.375);
    assert_eq!(files.len(), 2);

    for (statement, code) in [
        ("files=low.s1p fund=2k", code::BAD_VALUE),
        ("files=\"a/all.s1p\" fund=1k pull=source", code::BAD_VALUE),
        ("files=\"a/all.s1p\" fund=1k tuner=\"a/all.s1p\"", code::BAD_VALUE),
        ("files=loud.s1p fund=1k", code::REJECTED_ELEMENT),
        ("files=none.s1p fund=1k", code::UNREADABLE),
    ] {
        assert_eq!(read(statement).0, [code], "{statement}");
    }
}

/// The analysis needs more points than were asked for, and says so.
#[test]
fn periodic_analyses_take_enough_points() {
    for (statement, marked) in [(".pss 1k 1m out 10 6", "10"), (".hb 1k 5 8", "8")] {
        let text = format!("{CIRCUIT}{statement}");
        assert_eq!(problems(&text), [(code::MORE_POINTS, marked.to_owned())]);
        let points = match &compile(&text).elaborator.requests.analyses[..] {
            [AnalysisSpec::PeriodicSteadyState(request)] => request.points,
            [AnalysisSpec::HarmonicBalance(request)] => request.points.unwrap(),
            other => panic!("{other:?}"),
        };
        assert_eq!(points, 11);
    }
}

#[test]
fn periodic_analyses_tell_of_another_gate_charge() {
    for (statement, marked) in [(".hb 1k 5", ".hb"), (".pss 1k 1m g 64 6", ".pss")] {
        for level in [1, 2, 3] {
            let circuit = format!("V1 g 0 1\nM1 g g 0 0 mn\n.model mn nmos(level={level})\n");
            let found = problems(&format!("{circuit}{statement}"));
            assert_eq!(found.len(), 1, "{found:?}");
            assert_eq!(found[0].0, code::GATE_CHARGE);
            assert!(marked.ends_with(&found[0].1), "{found:?}");
            clean(&format!("{circuit}{statement}\n.options moscharge=conserving"));
        }
        let mesfet = format!("V1 g 0 1\nZ1 g g 0 mz\n.model mz nmf\n{statement}");
        assert_eq!(problems(&mesfet)[0].0, code::GATE_CHARGE);
        for others in
            ["M1 g g 0 mp\n.model mp vdmos", "M1 g g 0 0 mb w=1u l=1u\n.model mb nmos(level=8)"]
        {
            clean(&format!("V1 g 0 1\n{others}\n{statement}"));
        }
    }
}
