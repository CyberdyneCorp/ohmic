//! The public interface on real netlists.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::{CancelToken, SimError};
use ohmic_results::{MemorySink, Run, Silent, Table};
use ohmic_session::{BatchSettings, DeviceSetting, PointOutcome, Session, Variation, select};

const DIVIDER: &str = "\
divider
.param r=1k total={r+1k}
V1 in 0 10
R1 in out {r}
R2 out 0 1k
.op
.step param r 1k 4k 1k
.end
";

fn load(text: &str, overrides: &[(String, f64)]) -> Session {
    let (session, loaded) = Session::parse("deck.cir".into(), text.to_owned(), overrides);
    session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics))
}

fn output(point: &PointOutcome) -> f64 {
    let table = &point.analyses[0].tables[0];
    let column = table.info.variables.iter().position(|v| v.name == "v(out)").unwrap();
    table.columns[column][0]
}

fn assert_divides(point: &PointOutcome, r: f64) {
    let expected = 10.0 * 1e3 / (r + 1e3);
    assert!((output(point) - expected).abs() < 1e-6, "{r}: {}", output(point));
}

#[test]
fn run_all_follows_the_step_statement() {
    let cancel = CancelToken::default();
    let points = load(DIVIDER, &[]).run_all(&BatchSettings::new(&cancel)).unwrap();
    assert_eq!(points.len(), 4);
    for (index, (point, r)) in points.iter().zip([1e3, 2e3, 3e3, 4e3]).enumerate() {
        assert_eq!((point.index, point.variation.parameters[0].1), (index, r));
        assert_divides(point, r);
    }
}

#[test]
fn a_parameter_given_when_loading_stays() {
    let cancel = CancelToken::default();
    let session = load(DIVIDER, &[("r".to_owned(), 9e3)]);
    let points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    assert_eq!(points.len(), 1);
    assert_divides(&points[0], 9e3);
    // Also while a sweep of something else goes on.
    assert_eq!(session.step_points_except(|name| name == "other").unwrap().len(), 1);
}

#[test]
fn device_settings_reach_real_devices_after_parameters() {
    let cancel = CancelToken::default();
    let setting =
        DeviceSetting { instance: "r1".to_owned(), parameter: "r".to_owned(), value: 7e3 };
    let point = Variation {
        devices: vec![setting],
        ..Variation::of_parameters(vec![("r".to_owned(), 2e3)])
    };
    let mut seen = 0;
    load(DIVIDER, &[])
        .run_points(&[point], &BatchSettings::new(&cancel), |outcome| {
            seen += 1;
            assert_divides(&outcome, 7e3);
            Ok(())
        })
        .unwrap();
    assert_eq!(seen, 1);
}

#[test]
fn a_cancelled_batch_reports_it_at_every_point() {
    let cancel = CancelToken::default();
    cancel.cancel();
    let points = load(DIVIDER, &[]).run_all(&BatchSettings::new(&cancel)).unwrap();
    assert_eq!(points.len(), 4);
    assert!(points.iter().all(|point| matches!(point.failure(), Some(SimError::Cancelled))));
}

fn run_all(text: &str) -> Vec<PointOutcome> {
    let cancel = CancelToken::default();
    let points = load(text, &[]).run_all(&BatchSettings::new(&cancel)).unwrap();
    assert!(points.iter().all(|point| point.failure().is_none()), "{points:?}");
    points
}

#[test]
fn sources_elements_and_temperature_are_stepped() {
    let text = "divider\nV1 in 0 10\nR1 in out 1k\nR2 out 0 1k tc1=1e-2\n.op\n\
                .step V1 list 10 20\n.step r1 list 1k 3k\n.step temp 27 127 100\n";
    let points = run_all(text);
    let labels: Vec<_> = points.iter().map(|point| point.variation.to_string()).collect();
    assert_eq!(labels[1], "temper=27, v1=20, r1=1e3");
    assert_eq!(points.len(), 8);
    for (index, point) in points.iter().enumerate() {
        let supply = [10.0, 20.0][index % 2];
        let upper = [1e3, 3e3][index / 2 % 2];
        let lower = [1e3, 2e3][index / 4];
        let expected = supply * lower / (upper + lower);
        assert!((output(point) - expected).abs() < 1e-6, "{index}: {}", output(point));
    }
}

#[test]
fn stepped_currents_capacitors_and_inductors_have_their_values() {
    let text = "tank\nI1 0 out dc 0 ac 1\nI2 0 dc 1m\nR2 dc 0 1k\nR1 out 0 100\nC1 out 0 1u\n\
                L1 out 0 1m\n.op\n.ac lin 1 1k 1k\n.meas ac size find vm(out) at=1k\n\
                .step i2 list 1m 3m\n.step c1 list 1u 10u\n.step l1 list 1m 5m\n";
    let points = run_all(text);
    assert_eq!(points.len(), 8);
    let omega = std::f64::consts::TAU * 1e3;
    for (index, point) in points.iter().enumerate() {
        let current = [1e-3, 3e-3][index % 2];
        let capacitance = [1e-6, 1e-5][index / 2 % 2];
        let inductance = [1e-3, 5e-3][index / 4];
        let table = &point.analyses[0].tables[0];
        let column = table.info.variables.iter().position(|v| v.name == "v(dc)").unwrap();
        let voltage = table.columns[column][0];
        assert!((voltage - current * 1e3).abs() < 1e-6, "{index}: {voltage}");
        let expected = 1.0 / 0.01_f64.hypot(omega * capacitance - 1.0 / (omega * inductance));
        let size = *point.analyses[1].measurements[0].value.as_ref().unwrap();
        assert!((size / expected - 1.0).abs() < 1e-6, "{index}: {size} {expected}");
    }
}

#[test]
fn harmonics_follow_a_transient() {
    // A square wave with fast edges: odd harmonics fall as 1/n.
    let text = "square\nV1 out 0 pulse(-1 1 0 1n 1n 0.5m 1m)\nR1 out 0 1\n.tran 1u 3m\n\
                .ac lin 1 1 1\n.four 1k v(out) i(v1)\n";
    let point = &run_all(text)[0];
    assert!(point.analyses[1].fourier.is_empty(), "only a transient has harmonics");
    let four = &point.analyses[0].fourier;
    assert_eq!((four[0].signal.as_str(), four[1].signal.as_str()), ("v(out)", "i(v1)"));
    let harmonics = &four[0].result.as_ref().unwrap().harmonics;
    assert_eq!(harmonics.len(), 9);
    for (index, harmonic) in harmonics.iter().enumerate() {
        let n = (index + 1) as f64;
        let expected = if index % 2 == 0 { 4.0 / (std::f64::consts::PI * n) } else { 0.0 };
        // Two hundred points in a period give edges a width of 0.5 %.
        assert!((harmonic.magnitude - expected).abs() < 6e-3, "{n}: {}", harmonic.magnitude);
    }
}

/// Straight lines between ten points of a sine look like a distortion of 1.2 %.
#[test]
fn harmonics_of_a_coarse_waveform_give_a_warning() {
    let codes = |step: &str| {
        let text =
            format!("sine\nV1 out 0 sin(0 1 1k)\nR1 out 0 1\n.tran {step} 10m\n.four 1k v(out)\n");
        let point = run_all(&text).remove(0);
        point.diagnostics.iter().map(|found| found.code).collect::<Vec<_>>()
    };
    assert_eq!(codes("0.1m"), ["W0902"]);
    assert!(codes("5u").is_empty());
    // What the help says is enough, also for many harmonics.
    let of = |step: &str| {
        let text = format!(
            "sine\n.options dialect=ltspice\nV1 out 0 sin(0 1 1k)\nR1 out 0 1\n.tran 5u 10m 0 {step}\n.four 1k 100 v(out)\n"
        );
        run_all(&text).remove(0).diagnostics
    };
    let found = of("5u");
    let help = found[0].help.as_ref().unwrap();
    let step = help.split(' ').find(|word| word.contains("e-6")).unwrap();
    assert!(of(step).is_empty(), "{help}");
}

/// The edges of a pulse add time points, but the sine beside it has still ten in a period, and a
/// distortion of 1.2 %. Steps are as long where a wave stands still, which is no fault.
#[test]
fn harmonics_between_the_points_of_edges_give_a_warning() {
    let codes = |source: &str, step: &str| {
        let text = format!(
            "sine\nV1 out 0 {source}\nR1 out 0 1\nV2 p 0 pulse(0 1 0 1n 1n 10u 1m)\nR2 p 0 1\n\
             .tran {step} 10m\n.four 1k v(p) v(out)\n"
        );
        let point = run_all(&text).remove(0);
        point.diagnostics.iter().map(|found| found.code).collect::<Vec<_>>()
    };
    assert_eq!(codes("sin(0 1 1k)", "0.1m"), ["W0902"]);
    assert!(codes("sin(0 1 1k)", "20u").is_empty());
    assert!(codes("pulse(0 1 0 1u 1u 0.5m 1m)", "0.1m").is_empty());
}

/// With order 3 the resonator of 1 V grew to 5e15 V, with order 6 the steps became too short, and
/// so they did in the rectifier.
#[test]
fn a_high_order_of_integration_adds_no_energy() {
    let peak = |body: &str, order: u32| {
        let text = format!(
            "ring\n{body}\n.options method=gear maxord={order}\n.meas tran peak max v(c)\n"
        );
        let point = run_all(&text).remove(0);
        *point.analyses[0].measurements[0].value.as_ref().unwrap()
    };
    let resonator = "V1 a 0 pulse(0 1 0 1n 1n 1)\nR1 a b 1\nL1 b c 1u\nC1 c 0 1n\nR2 c 0 100k\n\
                     .tran 50n 100u";
    let rectifier = "V1 a 0 sin(0 5 1meg)\nL1 a b 1u\nD1 b c dm\nC1 c 0 1n\nR1 c 0 1k\n\
                     .model dm d(is=1e-14 cjo=5p tt=5n)\n.tran 10n 3u";
    for (body, expected) in [(resonator, 1.897), (rectifier, 5.228)] {
        for order in 2..=6 {
            let peak = peak(body, order);
            assert!((peak - expected).abs() < 1e-3, "{order}: {peak}");
        }
    }
}

#[test]
fn measurements_know_the_noise_totals() {
    let text = "noise\nV1 in 0 dc 0 ac 1\nR1 in out 1k\nC1 out 0 1n\n\
                .noise v(out) V1 dec 50 1 1g\n.meas noise low find onoise_spectrum at=10\n\
                .meas noise total param='onoise_total*1e6'\n";
    assert!(load(text, &[]).check_measures().is_empty());
    // One frequency has no total, and that is known before the simulation.
    let single = load(&text.replace("dec 50 1 1g", "lin 1 10 10"), &[]).check_measures();
    assert_eq!(single.len(), 1, "{single:?}");
    assert!(single[0].message.contains("onoise_total"), "{single:?}");
    let measured = &run_all(text)[0].analyses[0].measurements;
    let value = |index: usize| *measured[index].value.as_ref().unwrap();
    let boltzmann: f64 = 1.380_649e-23 * 300.15;
    assert!((value(0) / (4.0 * boltzmann * 1e3).sqrt() - 1.0).abs() < 1e-6, "{measured:?}");
    assert!((value(1) / (boltzmann / 1e-9).sqrt() / 1e6 - 1.0).abs() < 1e-3, "{measured:?}");
}

/// Three inverters. In the charge of a node the small error of one transistor
/// hides beside the large charge of another.
fn inverters(options: &str) -> [Vec<f64>; 2] {
    let mut text = String::from("chain\nVdd vdd 0 3.3\nV1 n0 0 pulse(0 3.3 1n 50p 50p 4n 10n)\n");
    for stage in 0..3 {
        let next = stage + 1;
        text += &format!("Mp{stage} n{next} n{stage} vdd vdd p w=5u l=0.5u ad=5p as=5p\n");
        text += &format!("Mn{stage} n{next} n{stage} 0 0 n w=2u l=0.5u ad=2p as=2p\n");
    }
    let shared = "level=1 lambda=0.05 tox=8n cgso=0.2n cgdo=0.2n cj=1m";
    text += &format!(".model n nmos({shared} vto=0.5 kp=200u)\n");
    text += &format!(".model p pmos({shared} vto=-0.5 kp=80u)\nC1 n3 0 20f\n");
    text += &format!(".options {options}\n.tran 3n 30n\n.end\n");
    let cancel = CancelToken::default();
    let mut points = load(&text, &[]).run_all(&BatchSettings::new(&cancel)).unwrap();
    let table = points.remove(0).analyses.remove(0).tables.remove(0);
    ["time", "v(n3)"].map(|name| {
        let column = table.info.variables.iter().position(|v| v.name == name).unwrap();
        table.columns[column].clone()
    })
}

#[test]
fn the_charge_of_every_transistor_is_integrated_accurately() {
    let exact = inverters("reltol=1e-6 vntol=1e-9 abstol=1e-14 chgtol=1e-18");
    let found = inverters("reltol=1e-4");
    let error = |(&time, &volts): (&f64, &f64)| {
        let after = exact[0].partition_point(|&t| t < time).clamp(1, exact[0].len() - 1);
        let ([t0, t1], [v0, v1]) =
            ([exact[0][after - 1], exact[0][after]], [exact[1][after - 1], exact[1][after]]);
        (volts - v0 - (v1 - v0) * (time - t0) / (t1 - t0)).abs()
    };
    let worst = found[0].iter().zip(&found[1]).map(error).fold(0.0, f64::max);
    // It was 0.12 V while only the sums at the nodes were judged.
    assert!(worst < 0.06, "{worst} V over {} points", found[0].len());
}

const DERIVED: &str = "\
Derived
.param k=3
v1 a 0 dc 1 ac 1 sin(1 0.5 1k)
r1 a d 1k
m1 d a 0 0 nm w=10u l=1u
.model nm nmos vto=0.4 kp=100u lambda=0.02
.subckt s p
r1 p 0 2k
d1 p 0 dd
.ends
.model dd d is=1e-14
x1 d s
.options reltol=1e-6 vntol=1e-9 abstol=1e-15
.save v(d) @m1[gm] @m1[id] @d.x1.d1[id] @r.x1.r1[i] @r1[p] (v(a)-v(d))*k
";

/// The columns of the only table of a netlist after `.save`, with their names.
fn saved(text: &str) -> (Vec<String>, Vec<Vec<f64>>) {
    let cancel = CancelToken::default();
    let session = load(text, &[]);
    let points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    let selection = select(&points[0].analyses[0].tables[0], &session.deck().saves).unwrap();
    let names = selection.table.info.variables.into_iter().map(|variable| variable.name);
    (names.collect(), selection.table.columns)
}

#[test]
fn quantities_and_expressions_agree_with_ngspice() {
    let (names, columns) = saved(&format!("{DERIVED}.dc v1 0.5 1 0.25\n.end\n"));
    assert_eq!(
        names[2..],
        ["@m1[gm]", "@m1[id]", "@d.x1.d1[id]", "@r.x1.r1[i]", "@r1[p]", "(v(a)-v(d))*k"]
    );
    // ngspice 47, with `let e = (v(a)-v(d))*3` for the last one.
    let expected = [
        [1.006599514e-4, 3.532092181e-4, 5.449190812e-4],
        [5.032997909e-6, 6.181161363e-5, 1.800667760e-4],
        [3.472315425e-9, 4.988137669e-7, 1.127367300e-5],
        [1.649878433e-4, 2.292298623e-4, 2.695531839e-4],
        [2.890826718e-5, 8.499573220e-5, 2.124229403e-4],
        [5.100729404e-1, 8.746208263e-1, 1.382680897],
    ];
    for ((name, column), expected) in names[2..].iter().zip(&columns[2..]).zip(expected) {
        for (value, reference) in column.iter().zip(expected) {
            assert!((value / reference - 1.0).abs() < 2e-5, "{name}: {value}, not {reference}");
        }
    }
    let (_, point) = saved(&format!("{DERIVED}.op\n.end\n"));
    // The operating point has no scale, and the same values as the sweep.
    for (column, swept) in point[1..].iter().zip(&columns[2..]) {
        assert!((column[0] / swept[2] - 1.0).abs() < 1e-6, "{column:?}, not {swept:?}");
    }
}

#[test]
fn quantities_follow_a_transient() {
    let text = format!("{DERIVED}.tran 2u 1m 0 2u\n.meas tran g75 find @m1[gm] at=0.75m\n.end\n");
    let cancel = CancelToken::default();
    let points = load(&text, &[]).run_all(&BatchSettings::new(&cancel)).unwrap();
    let measured = &points[0].analyses[0].measurements[0];
    // ngspice 47 measures 1.00668e-04.
    assert!((measured.value.as_ref().unwrap() / 1.00668e-4 - 1.0).abs() < 1e-5, "{measured:?}");
}

#[test]
fn outputs_that_do_not_exist_are_left_out() {
    let text = "t\nv1 a 0 1\nr1 a 0 1\n.save v(a) @r1[gm] @r9[i] v(a)*v(q) @r9[i]*2\n\
                .print ac max(v(a),2)\n.op\n.ac lin 1 1 1\n.end\n";
    let (session, loaded) = Session::parse("t.cir".into(), text.to_owned(), &[]);
    let messages: Vec<_> = loaded.diagnostics.iter().map(|found| &found.message).collect();
    assert_eq!(messages.len(), 5, "{messages:#?}");
    let session = session.unwrap();
    assert!(session.deck().derived.is_empty());
    assert_eq!(session.deck().saves.len(), 1);
}

/// `.print dc -i(v1)` is the usual way to show the current out of a source.
#[test]
fn the_first_output_can_be_negative() {
    let text = "t\nv1 a 0 dc 1 sin(0 1 1k)\nr1 a b 1k\nr2 b 0 1k\n";
    let (names, columns) = saved(&format!("{text}.dc v1 0 1 0.5\n.print dc -i(v1) v(b)\n.end\n"));
    assert_eq!(names[1..], ["-i(v1)", "v(b)"]);
    // The values of ngspice 47.
    for (value, reference) in columns[1].iter().zip([0.0, 2.5e-4, 5e-4]) {
        assert!((value - reference).abs() < 1e-9, "{value}, not {reference}");
    }
    let session = load(&format!("{text}.tran 10u 1m\n.four 1k -v(b)\n.end\n"), &[]);
    assert_eq!(session.deck().fourier[0].signals, ["-v(b)"]);
}

#[test]
fn a_changed_size_is_scaled_like_a_written_one() {
    let text = "scaled
V1 d 0 1
M1 d d 0 0 n w=2 l=1
R1 d 0 1k
.model n nmos vto=0.5 kp=1m
.option scale=1u
.op
.end
";
    let current = |session: &Session| {
        let point =
            session.run_all(&BatchSettings::new(&CancelToken::default())).unwrap().remove(0);
        let table = &point.analyses[0].tables[0];
        let column = table.info.variables.iter().position(|v| v.name == "i(v1)").unwrap();
        -table.columns[column][0]
    };
    let mut session = load(text, &[]);
    let set = |parameter: &str, instance: &str, value| DeviceSetting {
        instance: instance.to_owned(),
        parameter: parameter.to_owned(),
        value,
    };
    // kp/2 * w/l * (1 - 0.5)^2, and 1 mA through the resistor.
    assert!((current(&session) - 1.25e-3).abs() < 1e-9);
    session.alter(&set("w", "m1", 4.0)).unwrap();
    assert!((current(&session) - 1.5e-3).abs() < 1e-9);
    session.alter(&set("r", "r1", 2e3)).unwrap();
    assert!((current(&session) - 1e-3).abs() < 1e-9);
}

/// The diode loses its stored charge between two time steps. With the trapezoidal
/// rule alone its current then jumps between two values up to the next corner.
#[test]
fn a_diode_without_charge_has_no_current() {
    let points = run_all(
        "a diode is switched off\nV1 in 0 pwl(0 2 1n 2 3n -2)\nD1 in out fast\nR1 out 0 5\n\
         .model fast d(tt=0.5n rs=100)\n.tran 0.1n 5n\n.end\n",
    );
    let table = &points[0].analyses[0].tables[0];
    let column = |name: &str| {
        let at = table.info.variables.iter().position(|variable| variable.name == name).unwrap();
        &table.columns[at]
    };
    let (time, out) = (column("time"), column("v(out)"));
    let lowest = out.iter().copied().fold(0.0, f64::min);
    assert!(lowest < -0.03, "the charge drives {lowest} V");
    let late: Vec<f64> =
        time.iter().zip(out).filter(|(time, _)| **time > 2.3e-9).map(|(_, out)| *out).collect();
    assert!(late.len() > 10);
    assert!(late.iter().all(|out| out.abs() < 1e-9), "{late:?}");
}

/// What a transient analysis of a ring of inverters says.
fn warnings_of_a_ring(stages: usize, start: &str) -> Vec<String> {
    let inverters: String = (0..stages)
        .map(|index| format!("X{index} n{index} n{} dd inv\n", (index + 1) % stages))
        .collect();
    let points = run_all(&format!(
        "ring\nVdd dd 0 3\n.subckt inv in out dd\nMp out in dd dd p w=4u l=1u\n\
         Mn out in 0 0 n w=2u l=1u\nC1 out 0 10f\n.ends\n{inverters}{start}\n\
         .model n nmos(vto=0.7 kp=1e-4 lambda=0.02)\n\
         .model p pmos(vto=-0.7 kp=5e-5 lambda=0.02)\n.tran 10p 5n\n.end\n"
    ));
    points[0].analyses[0].warnings.iter().map(ToString::to_string).collect()
}

/// All nodes of a ring rest at the same voltage, and without noise nothing starts it.
#[test]
fn a_ring_that_rests_gives_a_warning() {
    let warned = warnings_of_a_ring(3, "");
    assert!(warned.len() == 1 && warned[0].contains("Start an oscillator"), "{warned:?}");
    // It runs, and a chain with a given input rests for good.
    assert!(warnings_of_a_ring(3, ".ic v(n0)=0").is_empty());
    assert!(warnings_of_a_ring(3, "Vin n0 0 1.5").is_empty());
}

/// Nothing in a passive circuit can grow, however far apart its rates are. Rounding made one of
/// them positive in the first circuit, and the second one is too much for the search for them.
#[test]
fn a_passive_circuit_at_rest_is_stable() {
    let stiff = "V1 n1 0 5\nR1 n3 0 541.793\nR2 n13 n12 8077.77\nC1 n7 n1 1.24109e-16\n\
                 C2 n4 n2 0.000289716\nL1 n13 m8 3.91437e-11\nR3 m8 n4 0.0773164\n\
                 C3 n7 n2 1.16854e-06\nL2 n13 m11 2.75505e-11\nR4 m11 n3 92.6347\n\
                 R5 n10 n2 4.04544e+08\nC4 n7 n3 1.33507e-08\nC5 n12 n2 6.91994e-15\n.tran 10m 100\n";
    let stage = |at: usize| {
        let next = at + 1;
        format!(
            "R{at} n{at} n{next} 1k\nC{at} n{next} 0 1p\nL{at} n{next} k{at} 1n\nRk{at} k{at} 0 1meg\n"
        )
    };
    let ladder: String = (0..60).map(stage).collect();
    for circuit in [stiff, &format!("V1 n0 0 1\n{ladder}.tran 1n 100n\n")] {
        let points = run_all(&format!("passive\n{circuit}.end\n"));
        let analysis = &points[0].analyses[0];
        assert!(analysis.error.is_none(), "{:?}", analysis.error);
        assert!(analysis.warnings.is_empty(), "{:?}", analysis.warnings);
    }
}

/// A digital circuit can have many more nodes than anybody looks at.
#[test]
fn columns_without_a_name_can_be_left_out_of_memory() {
    let text = "t\nv1 a 0 pulse(0 1 0 1n 1n 5n 10n)\nr1 a b 1\nr2 b c 1\nr3 c 0 2\nr4 a d 1\nc1 d 0 1n\n\
        .save v(c) v(a,b)\n.meas tran high max v(d)\n.four 100meg v(b)\n.tran 1n 20n\n.end\n";
    let (session, _) = Session::parse("t.cir".into(), text.to_owned(), &[]);
    let session = session.unwrap();
    let cancel = CancelToken::default();
    let run = |only_named| {
        let settings = BatchSettings { only_named, ..BatchSettings::new(&cancel) };
        session.run_all(&settings).unwrap().remove(0).analyses.remove(0)
    };
    let (all, few) = (run(false), run(true));
    let names = |table: &Table| -> Vec<String> {
        table.info.variables.iter().map(|variable| variable.name.clone()).collect()
    };
    assert_eq!(names(&all.tables[0]).len(), 6);
    assert_eq!(names(&few.tables[0]), ["time", "v(a)", "v(b)", "v(c)", "v(d)"]);
    assert_eq!((&few.measurements, &few.fourier), (&all.measurements, &all.fourier));
    let saves = &session.deck().saves;
    assert_eq!(select(&few.tables[0], saves).unwrap(), select(&all.tables[0], saves).unwrap());
}

/// ngspice 47 has `f` in `par`, too: 2.99969.
#[test]
fn measurements_use_the_functions_of_the_netlist() {
    let text = "test\n.func f(x,y) {x*y+p}\n.param p=1\nV1 a 0 sin(0 1 1meg)\nR1 a 0 1k\n\
                .meas tran m max par('f(v(a),2)')\n.meas tran n param='f(m,3)'\n.tran 10n 2u\n.end\n";
    let (session, loaded) = Session::parse("test.cir".into(), text.to_owned(), &[]);
    assert_eq!(loaded.diagnostics, []);
    let mut session = session.unwrap();
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    let analysis = session.analyses()[0].clone();
    session.run(&analysis, &mut run).unwrap();
    let (measured, _) = session.measure(&sink.into_tables());
    let m = measured[0].value.clone().unwrap();
    assert!((m - 2.99969).abs() < 1e-3, "{m}");
    assert_eq!(measured[1].value, Ok(3.0 * m + 1.0));
}
