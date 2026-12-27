//! The converters of `PSpice`, checked against results worked out by hand from
//! the *PSpice Reference Guide* of 31 May 2000.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod digital;

use digital::{NS, column, history, load, run, simulate};
use ohmic_base::CancelToken;
use ohmic_results::Table;
use ohmic_session::BatchSettings;

const MODELS: &str = ".model io uio()\n\
    .model adc uadc(tpcsty=10n tpsdty=20n tpdsty=5n)\n\
    .model dac udac(tswty=20n)\n";

/// A waveform at a time in nanoseconds, on the line between two points.
fn at(table: &Table, name: &str, time: f64) -> f64 {
    let (times, values) = (column(table, "time"), column(table, name));
    let next = times.partition_point(|&other| other < time * NS).max(1);
    let share = (time * NS - times[next - 1]) / (times[next] - times[next - 1]);
    values[next - 1] + share * (values[next] - values[next - 1])
}

#[track_caller]
fn close(found: f64, expected: f64) {
    assert!((found - expected).abs() < 1e-6, "{found}, not {expected}");
}

fn warnings(text: &str) -> Vec<String> {
    let (session, messages) = load(text);
    assert!(messages.is_empty(), "{messages:?}");
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    let outcome = points.remove(0).analyses.remove(0);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    outcome.warnings.iter().map(ToString::to_string).collect()
}

/// A converter with 3 bits at 8 V, so that one step is one volt.
fn adc(input: &str, convert: &str) -> String {
    format!(
        "{MODELS}Vin in 0 {input}\nVref ref 0 8\n\
         U1 ADC(3) $G_DPWR $G_DGND in ref 0 conv stat over b2 b1 b0 adc io\n\
         U2 STIM(1, 1) $G_DPWR $G_DGND conv io {convert}\n.tran 1n 500n\n"
    )
}

/// The guide: the status rises `tpcs` after the input, the data are unknown from
/// then on for `tpsd`, and the status falls `tpds` later.
#[test]
fn a_conversion_has_three_delays() {
    let table = run(&adc("5.2", "0 0 100n 1 120n 0"));
    assert_eq!(history(&table, "v(stat)"), "0 1100:1 1350:0");
    let expected =
        [("over", "X 1300:0"), ("b2", "X 1300:1"), ("b1", "X 1300:0"), ("b0", "X 1300:1")];
    for (node, expected) in expected {
        assert_eq!(history(&table, &format!("v({node})")), expected, "{node}");
    }
}

/// The second conversion begins while the data are valid.
#[test]
fn data_are_unknown_between_two_results() {
    let table = run(&adc("pwl(0 5 200n 5 201n 9)", "0 0 100n 1 120n 0 300n 1 301n 0"));
    assert_eq!(history(&table, "v(stat)"), "0 1100:1 1350:0 3100:1 3350:0");
    assert_eq!(history(&table, "v(b1)"), "X 1300:0 3100:X 3300:1");
    assert_eq!(history(&table, "v(over)"), "X 1300:0 3100:X 3300:1");
    // Without that delay they go from one to the other at once.
    let table = run(&format!(
        "{}U3 ADC(3) $G_DPWR $G_DGND in ref 0 conv s o c2 c1 c0 direct io\n\
         .model direct uadc(tpcsty=10n tpdsty=5n)",
        adc("pwl(0 5 200n 5 201n 9)", "0 0 100n 1 120n 0 300n 1 301n 0")
    ));
    assert_eq!(history(&table, "v(s)"), "0 1100:1 1150:0 3100:1 3150:0");
    assert_eq!(history(&table, "v(c1)"), "X 1100:0 3100:1");
}

/// Without any delay the sample is taken at the edge itself.
#[test]
fn a_converter_can_be_immediate() {
    let table = run(&format!(
        "{MODELS}.model fast uadc()\nVin in 0 pwl(0 0 400n 8)\nVref ref 0 8\n\
         U1 ADC(3) $G_DPWR $G_DGND in ref 0 conv stat over b2 b1 b0 fast io\n\
         U2 STIM(1, 1) $G_DPWR $G_DGND conv io 0 0 REPEAT FOREVER +50n 1 +10n 0 ENDREPEAT\n\
         .tran 1n 400n"
    ));
    // At 50, 110, 170, 230, 290 and 350 ns: 1, 2.2, 3.4, 4.6, 5.8 and 7 V.
    assert_eq!(history(&table, "v(b2)"), "X 500:0 2300:1");
    assert_eq!(history(&table, "v(b1)"), "X 500:0 1100:1 2300:0 2900:1");
    assert_eq!(history(&table, "v(b0)"), "X 500:1 1100:0 1700:1 2900:0 3500:1");
}

#[test]
fn a_result_out_of_range_has_a_sign() {
    for (volts, word) in [("7.4", "0111"), ("7.6", "1111"), ("-0.4", "0000"), ("-0.6", "1000")] {
        let table = run(&adc(volts, "0 0 100n 1"));
        let found: String = ["v(over)", "v(b2)", "v(b1)", "v(b0)"]
            .map(|name| at(&table, name, 400.0).to_string())
            .concat();
        assert_eq!(found, word, "{volts} V");
    }
}

/// From 4.0 to 5.2 V in the 10 ns of the sample: 100 or 101.
#[test]
fn a_moving_input_makes_bits_unknown() {
    let deck = adc("pwl(0 4 100n 4 110n 5.2)", "0 0 100n 1");
    let table = run(&deck);
    assert_eq!(history(&table, "v(b2)"), "X 1300:1");
    assert_eq!(history(&table, "v(b1)"), "X 1300:0");
    assert_eq!(history(&table, "v(b0)"), "X");
    let found = warnings(&deck);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("`u1` at 110 ns"), "{found:?}");
    assert!(found[0].contains("the result is between 4 and 5"), "{found:?}");
    // The time in which the input that starts it rises belongs to the sample.
    let slow = adc("pwl(0 4 90n 4 95n 5.2)", "0 0 88n R 100n 1");
    let table = run(&slow);
    assert_eq!(history(&table, "v(stat)"), "0 1100:1 1350:0");
    assert_eq!(history(&table, "v(b0)"), "X");
    assert_eq!(warnings(&slow).len(), 1);
    // An extreme between the ends counts, too.
    let pulse = adc("pwl(0 4 102n 4 105n 5.2 108n 4)", "0 0 100n 1");
    assert!(warnings(&pulse)[0].contains("between 4 and 5"));
}

#[test]
fn a_start_during_a_conversion_has_no_effect() {
    let deck = adc("5.2", "0 0 100n 1 105n 0 115n 1 120n 0 135n 1");
    assert_eq!(history(&run(&deck), "v(stat)"), "0 1100:1 1350:0 1450:1 1700:0");
    let found = warnings(&deck);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("`u1` at 115 ns: a conversion was still running"), "{found:?}");
    // It is not known whether this is a start.
    let table = run(&adc("5.2", "0 0 100n X 300n 0"));
    assert_eq!(history(&table, "v(stat)"), "0 1100:X 1350:0");
    assert_eq!(history(&table, "v(b2)"), "X");
}

/// The guide: the voltage is the reference times the number over 2^n, and moves in
/// a straight line within the switching time.
#[test]
fn a_dac_moves_in_straight_lines() {
    let table = run(&format!(
        "{MODELS}Vref ref low 8\nVlow low 0 1\nU1 DAC(3) $G_DPWR $G_DGND out ref low d2 d1 d0 dac io\n\
         Rload out 0 1k\n\
         U2 STIM(3, 3) $G_DPWR $G_DGND d2 d1 d0 io 0 0 100n 5 200n 7 210n 1 300n X\n\
         .tran 1n 400n"
    ));
    for (time, volts) in [
        (99.0, 1.0),
        (100.0, 1.0),
        (110.0, 3.5),
        (120.0, 6.0),
        (190.0, 6.0),
        (210.0, 7.0),
        // The next change starts where the output is and takes as long.
        (220.0, 4.5),
        (230.0, 2.0),
        (300.0, 2.0),
        // All bits unknown: half way between 0 and 7.
        (320.0, 4.5),
        (390.0, 4.5),
    ] {
        close(at(&table, "v(out)", time), volts);
    }
}

/// The usual switching time is 10 ns for each of the three choices.
#[test]
fn a_dac_has_a_usual_switching_time() {
    let deck = |choice| {
        run(&format!(
            "{MODELS}.model usual udac()\nVref ref 0 8\n\
             U1 DAC(1) $G_DPWR $G_DGND out ref 0 d0 usual io {choice}\n\
             U2 STIM(1, 1) $G_DPWR $G_DGND d0 io 0 0 100n 1\n.tran 1n 200n"
        ))
    };
    for choice in ["", "MNTYMXDLY=1", "MNTYMXDLY=3"] {
        let table = deck(choice);
        close(at(&table, "v(out)", 105.0), 2.0);
        close(at(&table, "v(out)", 110.0), 4.0);
    }
}

/// The reference may move, and the output is there at rest and in `.ac`.
#[test]
fn a_dac_multiplies() {
    let table = run(&format!(
        "{MODELS}Vref ref 0 sin(0 1 10meg)\n\
         U1 DAC(2) $G_DPWR $G_DGND out ref 0 $D_HI $D_HI dac io\n.tran 1n 200n 0 0.2n"
    ));
    for time in [12.5, 25.0, 40.0, 77.0] {
        let sine = (std::f64::consts::TAU * 0.01 * time).sin();
        assert!((at(&table, "v(out)", time) - 0.75 * sine).abs() < 1e-4, "{time}");
    }
    let (session, _) = load(&format!(
        "{MODELS}Vref ref 0 dc 2 ac 1\nU1 DAC(2) $G_DPWR $G_DGND out ref 0 $D_HI $D_LO dac io\n\
         .ac lin 1 1k 1k"
    ));
    close(column(&simulate(&session), "v(out)")[0], 0.5);
}

/// An analog signal goes to digital and back.
#[test]
fn a_signal_survives_both_converters() {
    let table = run(&format!(
        "{MODELS}.model fast uadc(tpcsty=1n tpsdty=2n tpdsty=1n)\n.model quick udac(tswty=1n)\n\
         Vin in 0 sin(2.5 2.4 1meg)\nVref ref 0 5\n\
         U1 ADC(8) $G_DPWR $G_DGND in ref 0 conv stat over b7 b6 b5 b4 b3 b2 b1 b0 fast io\n\
         U2 STIM(1, 1) $G_DPWR $G_DGND conv io 0 0 REPEAT FOREVER +10n 1 +10n 0 ENDREPEAT\n\
         U3 DAC(8) $G_DPWR $G_DGND out ref 0 b7 b6 b5 b4 b3 b2 b1 b0 quick io\n\
         .tran 2n 1u"
    ));
    let mut worst: f64 = 0.0;
    for index in 1..49 {
        let time = 20.0 * f64::from(index);
        let sampled = 2.5 + 2.4 * (std::f64::consts::TAU * 1e-3 * (time - 10.0)).sin();
        worst = worst.max((at(&table, "v(out)", time) - sampled).abs());
    }
    // One step is 5/256 V. The input moves by up to 15 mV in a sample. With several
    // possible numbers the output is in the middle of what the bits allow.
    assert!(worst < 1.6 * 5.0 / 256.0, "{worst}");
}

#[test]
fn converters_need_analog_and_digital_nodes() {
    let table = run(&format!(
        "{MODELS}Vin in 0 5.2\nVref ref 0 8\nVconv conv 0 pwl(0 0 100n 0 100.1n 5)\n\
         U1 ADC(3) $G_DPWR $G_DGND in ref 0 conv stat over b2 b1 b0 adc io\n\
         Rload stat 0 100k\n.tran 1n 300n"
    ));
    // The interface between the voltage and the input adds its own delay.
    let times: Vec<f64> =
        [105.0, 120.0, 150.0].iter().map(|time| at(&table, "v(stat)", *time)).collect();
    assert!(times[0] < 0.1 && times[1] > 4.5 && times[2] < 0.1, "{times:?}");
}

/// A sine beyond both ends of the range. The numbers and the flags were recorded with
/// ngspice 47 from `floor(v(in)/5*64 + 0.5)`, limited to 0 and 63, at the edges.
#[test]
fn codes_agree_with_ngspice() {
    const CODES: [u32; 40] = [
        34, 41, 48, 54, 59, 63, 63, 63, 63, 63, 63, 62, 57, 52, 45, 38, 31, 24, 17, 11, 5, 1, 0, 0,
        0, 0, 0, 1, 6, 11, 18, 25, 32, 39, 46, 52, 58, 63, 63, 63,
    ];
    const OVER: &str = "0000011111100000000000111110000000000011";
    let table = run(&format!(
        "{MODELS}Vin in 0 sin(2.5 2.9 310k)\nVref ref 0 5\n.model fast uadc(tpsdty=5n)\n\
         U1 ADC(6) $G_DPWR $G_DGND in ref 0 conv $D_NC over b5 b4 b3 b2 b1 b0 fast io\n\
         U2 STIM(1, 1) $G_DPWR $G_DGND conv io 0 0 REPEAT FOREVER +25n 1 +75n 0 ENDREPEAT\n\
         .tran 1n 4u 0 1n"
    ));
    let level = |name: &str, time: f64| {
        let times = column(&table, "time");
        column(&table, name)[times.partition_point(|&other| other <= time * NS) - 1]
    };
    for (index, (expected, over)) in CODES.into_iter().zip(OVER.chars()).enumerate() {
        let time = 100.0 * index as f64 + 40.0;
        let code: f64 =
            (0..6).map(|bit| level(&format!("v(b{bit})"), time) * f64::from(1 << bit)).sum();
        assert_eq!((code, level("v(over)", time) == 1.0), (f64::from(expected), over == '1'));
    }
}

/// The resistors of 1/`GMIN` are open then.
#[test]
fn converters_work_without_gmin() {
    let table = run(&format!(".options gmin=0\n{}", adc("5.2", "0 0 100n 1")));
    assert_eq!(history(&table, "v(b2)"), "X 1300:1");
}
