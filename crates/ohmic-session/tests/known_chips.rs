//! The timer 555, the op-amp 741, the SAR converter and the PLL of the examples do what the formulas of
//! their circuits say, and a fault in one of the models does not stay hidden.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::collections::BTreeMap;
use std::f64::consts::TAU;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::{CancelToken, Distribution};
use ohmic_session::{AnalysisOutcome, BatchSettings, LoadContext, NetlistFiles, Session};

const TIMER: &str = include_str!("../../../examples/timer555.va");
const MIXED_TIMER: &str = include_str!("../../../examples/timer555_ams.vams");
const BENCH: &str = include_str!("../../../examples/tb_timer555_ams.vams");
const OPAMP: &str = include_str!("../../../examples/opamp741.va");
const CONVERTER: &str = include_str!("../../../examples/sar_adc_10b.vams");
const CONVERTER_BENCH: &str = include_str!("../../../examples/tb_sar_adc_10b.vams");
const PLL: &str = include_str!("../../../examples/pll_cp_intn.vams");
const PLL_BENCH: &str = include_str!("../../../examples/tb_pll_cp_intn.vams");

const ASTABLE: &str = include_str!("../../../examples/timer555_astable.cir");
const ONE_SHOT: &str = include_str!("../../../examples/timer555_oneshot.cir");
const RESET: &str = include_str!("../../../examples/timer555_reset.cir");
const PRIORITY: &str = include_str!("../../../examples/timer555_priority.cir");
const BENCH_DECK: &str = include_str!("../../../examples/timer555_bench.cir");
const AMPLIFIER: &str = include_str!("../../../examples/opamp741_amplifier.cir");
const RECOVERY: &str = include_str!("../../../examples/opamp741_recovery.cir");
const OPEN_LOOP: &str = include_str!("../../../examples/opamp741_open_loop.cir");
const CONVERTER_DECK: &str = include_str!("../../../examples/sar_adc_10b.cir");
const PLL_DECK: &str = include_str!("../../../examples/pll_cp_intn.cir");

/// Files in memory.
#[derive(Debug)]
struct Memory(BTreeMap<PathBuf, String>);

impl NetlistFiles for Memory {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        let is_known = self.0.contains_key(path);
        is_known.then(|| path.to_owned()).ok_or_else(|| Error::from(ErrorKind::NotFound))
    }

    fn read(&self, identity: &Path) -> Result<Vec<u8>> {
        Ok(self.0[identity].clone().into_bytes())
    }
}

/// The models under test.
#[derive(Clone)]
struct Models {
    timer: String,
    mixed_timer: String,
    opamp: String,
    converter: String,
    pll: String,
}

impl Models {
    fn right() -> Self {
        let models = [TIMER, MIXED_TIMER, OPAMP, CONVERTER, PLL].map(str::to_owned);
        let [timer, mixed_timer, opamp, converter, pll] = models;
        Self { timer, mixed_timer, opamp, converter, pll }
    }

    fn run(&self, deck: &str) -> Vec<AnalysisOutcome> {
        let files = [
            ("sar_adc_10b.vams", &self.converter[..]),
            ("tb_sar_adc_10b.vams", CONVERTER_BENCH),
            ("timer555.va", &self.timer),
            ("timer555_ams.vams", &self.mixed_timer),
            ("tb_timer555_ams.vams", BENCH),
            ("opamp741.va", &self.opamp),
            ("pll_cp_intn.vams", &self.pll),
            ("tb_pll_cp_intn.vams", PLL_BENCH),
            ("wobble.vams", WOBBLE),
        ];
        let files = files.map(|(name, text)| (PathBuf::from(name), text.to_owned()));
        let context =
            LoadContext { files: Arc::new(Memory(files.into())), ..LoadContext::default() };
        let (session, loaded) = Session::parse_in("deck.cir".into(), deck.to_owned(), &[], context);
        assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
        let cancel = CancelToken::default();
        let mut points = session.unwrap().run_all(&BatchSettings::new(&cancel)).unwrap();
        points.remove(0).analyses
    }

    /// What `.meas` finds. A measurement without a value is not a number.
    fn measure(&self, deck: &str) -> BTreeMap<String, f64> {
        let outcomes = self.run(deck);
        let all = outcomes.iter().inspect(|outcome| {
            let texts: Vec<_> = outcome.warnings.iter().map(ToString::to_string).collect();
            assert!(outcome.error.is_none() && texts.is_empty(), "{:?} {texts:?}", outcome.error);
        });
        let all = all.flat_map(|outcome| &outcome.measurements);
        all.map(|one| (one.name.clone(), *one.value.as_ref().unwrap_or(&f64::NAN))).collect()
    }
}

/// Collects what is not as it should be.
#[derive(Default)]
struct Report(Vec<String>);

impl Report {
    /// `tolerance` is a share of `expected`, or of 1 V if that is zero.
    fn check(&mut self, what: &str, found: f64, expected: f64, tolerance: f64) {
        let allowed = tolerance * if expected == 0.0 { 1.0 } else { expected.abs() };
        let is_right = (found - expected).abs() <= allowed;
        if !is_right {
            self.0.push(format!("{what}: {found:e} and not {expected:e}"));
        }
    }
}

/// The period and duty cycle of the astable for a timer whose switch has resistances: twice an
/// RC between the voltages 5/3 and 10/3.
fn astable() -> [f64; 2] {
    let (supply, ra, rb, c, on, off) = (5.0, 1e4, 1e4, 1e-7, 10.0, 1e7);
    let time = |switch: f64, from: f64, to: f64| {
        let end = supply * switch / (switch + ra);
        let tau = (switch * ra / (switch + ra) + rb) * c;
        tau * ((end - from) / (end - to)).ln()
    };
    let high = time(off, supply / 3.0, 2.0 * supply / 3.0);
    let low = time(on, 2.0 * supply / 3.0, supply / 3.0);
    [high + low, high / (high + low)]
}

/// Every row of the table for the timer, in Verilog-A or in Verilog-AMS.
fn check_timer(models: &Models, is_mixed: bool) -> Vec<String> {
    let measure = |deck: &str| {
        let names = [("timer555.va", "timer555_ams.vams"), ("m555 timer555", "m555 timer555_ams")];
        let mixed = names.iter().fold(deck.to_owned(), |deck, (from, to)| deck.replace(from, to));
        models.measure(if is_mixed { &mixed } else { deck })
    };
    let mut report = Report::default();
    let simple = 2f64.ln() * 30e3 * 100e-9;
    let [period, duty] = astable();
    // The second one has its supply from the beginning, and starts with an empty capacitor.
    let with_uic =
        ASTABLE.replace("pwl(0 0 1u 5)", "5").replace(".tran 10u 10m", ".tran 10u 10m uic");
    for (deck, name) in [(ASTABLE, "rising supply"), (&with_uic, "uic")] {
        let found = measure(deck);
        report.check(
            &format!("{name}: period by the simple formula"),
            found["period"],
            simple,
            4e-3,
        );
        report.check(&format!("{name}: period"), found["period"], period, 1e-3);
        report.check(&format!("{name}: duty cycle"), found["duty"], duty, 1e-3);
        report.check(&format!("{name}: low end"), found["low_end"], 5.0 / 3.0, 1e-3);
        report.check(&format!("{name}: high end"), found["high_end"], 10.0 / 3.0, 1e-3);
    }
    let found = measure(ONE_SHOT);
    report.check("one-shot: before", found["before"], 0.0, 1e-6);
    report.check("one-shot: width", found["width"], 3f64.ln() * 1e4 * 100e-9, 5e-4);
    report.check("one-shot: after", found["after"], 0.0, 1e-6);
    let found = measure(RESET);
    for (name, expected) in [("idle", 0.0), ("set", 5.0), ("in_reset", 0.0), ("released", 5.0)] {
        report.check(&format!("reset: {name}"), found[name], expected, 1e-6);
    }
    let found = measure(PRIORITY);
    for (name, expected) in [("set", 5.0), ("both", 5.0), ("threshold", 0.0)] {
        report.check(&format!("priority: {name}"), found[name], expected, 1e-6);
    }
    report.check("priority: discharged", found["discharged"], 5.0 * 10.0 / 10_010.0, 1e-3);
    report.0
}

/// Every row of the table for the op-amp.
fn check_opamp(models: &Models) -> Vec<String> {
    let mut report = Report::default();
    // The load of the output resistance: 10 kohm beside the 20 kohm of the feedback.
    let share = 1.0 / (1.0 + 75.0 / (1e4 * 2e4 / 3e4));
    let found = models.measure(AMPLIFIER);
    report.check("offset", found["offset"], 2e-3, 5e-3);
    report.check("output", found["top"], 10.002, 1e-4);
    report.check("slew rate up", 6.0 / found["t_up"], 0.5e6, 0.02);
    report.check("slew rate down", 6.0 / found["t_down"], 0.5e6, 0.02);
    report.check("bandwidth", found["bandwidth"], 0.5e6 * share, 5e-3);
    let found = models.measure(OPEN_LOOP);
    report.check("open loop: gain", found["gain"], 100.0, 1e-4);
    report.check("open loop: corner", found["corner"], 10.0, 2e-3);
    report.check("open loop: unity", found["unity"], 1e6, 2e-3);
    let found = models.measure(RECOVERY);
    report.check("limit", found["limit"], 13.0 * share, 2e-3);
    report.check("recovery", found["recovery"], 3.0 / 0.5e6, 0.04);
    report.0
}

/// Puts a fault into a model.
fn faulty(model: &str, from: &str, to: &str) -> String {
    assert_eq!(model.matches(from).count(), 1, "{from}");
    model.replace(from, to)
}

#[test]
fn the_timer_does_what_the_formulas_say() {
    assert_eq!(check_timer(&Models::right(), false), [""; 0]);
}

#[test]
fn the_timer_with_a_digital_latch_does_the_same() {
    assert_eq!(check_timer(&Models::right(), true), [""; 0]);
}

/// Each fault shows in the row that it belongs to.
#[test]
fn faults_of_the_timer_are_found() {
    let divider = (
        "I(n_1_3, gnd)  <+ V(n_1_3, gnd) / r_div",
        "I(n_1_3, gnd) <+ V(n_1_3, gnd) / (0.7 * r_div)",
    );
    let switch = ("level / r_off + (1.0 - level) / r_on", "level / r_on + (1.0 - level) / r_off");
    let faults = [
        (false, divider, "period"),
        (false, switch, "period"),
        (false, ("transition(q, td,", "transition(q, 100 * td,"), "one-shot: width"),
        (false, ("(V(rst, gnd) <= v_rst)", "(V(rst, gnd) <= -v_rst)"), "reset: in_reset"),
        (
            false,
            (
                "else if (V(trig, gnd) <= V(n_1_3, gnd))",
                "else if (V(trig, gnd) <= V(n_1_3, gnd) && V(thrs, gnd) < V(cont, gnd))",
            ),
            "priority: both",
        ),
        // A latch that only listens to crossings never starts.
        (
            false,
            ("@(cross(V(rst, gnd) - v_rst)) ;", "@(cross(V(trig, gnd) - V(n_1_3, gnd)))"),
            "uic: period",
        ),
        (true, divider, "period"),
        (true, switch, "period"),
        (true, ("if (reset)", "if (reset && 0)"), "reset: in_reset"),
        (true, ("else if (trigger)", "else if (trigger && !threshold)"), "priority: both"),
        (
            true,
            ("(reset or trigger or threshold)", "(posedge reset or trigger or threshold)"),
            "reset: released",
        ),
    ];
    for (is_mixed, (from, to), row) in faults {
        let mut models = Models::right();
        let model = if is_mixed { &mut models.mixed_timer } else { &mut models.timer };
        *model = faulty(model, from, to);
        let report = check_timer(&models, is_mixed);
        assert!(report.iter().any(|line| line.contains(row)), "{to}: {report:?}");
    }
}

/// The levels count in a sweep too, where nothing crosses. The two ways differ: a latch.
#[test]
fn the_timer_is_a_latch_in_a_sweep() {
    let deck = |sweep: &str| {
        format!(
            "test\n.hdl \"timer555.va\"\n.model m555 timer555\nVcc vcc 0 5\nVin in 0 0\n\
             Rd vcc d 10k\nN1 0 in out vcc c in d vcc m555\n.dc Vin {sweep}\n\
             .meas dc turn when v(out)=2.5\n.end\n"
        )
    };
    let up = Models::right().measure(&deck("0 5 0.1"))["turn"];
    let down = Models::right().measure(&deck("5 0 -0.1"))["turn"];
    assert!((up - 3.35).abs() < 0.06 && (down - 1.65).abs() < 0.06, "{up} {down}");
}

/// The bench finds the right cycles right, and fails the run for a wrong resistor.
#[test]
fn the_test_bench_checks_the_timer() {
    let mut models = Models::right();
    let [outcome] = &models.run(BENCH_DECK)[..] else { panic!("one analysis") };
    assert!(outcome.error.is_none() && outcome.warnings.is_empty(), "{:?}", outcome.warnings);
    assert!(
        outcome.texts.iter().any(|text| text.contains("PASS: 5 cycles")),
        "{:?}",
        outcome.texts
    );

    let part = "I(vcc, cont)   <+ V(vcc, cont) / r_div";
    models.mixed_timer = faulty(MIXED_TIMER, part, "I(vcc, cont) <+ V(vcc, cont) / (0.7 * r_div)");
    let [outcome] = &models.run(BENCH_DECK)[..] else { panic!("one analysis") };
    assert!(outcome.warnings.iter().any(|warning| warning.is_failure()), "{:?}", outcome.warnings);
    assert!(!outcome.texts.iter().any(|text| text.contains("PASS")), "{:?}", outcome.texts);
}

#[test]
fn the_opamp_does_what_the_formulas_say() {
    assert_eq!(check_opamp(&Models::right()), [""; 0]);
}

#[test]
fn faults_of_the_opamp_are_found() {
    let faults = [
        ("+ v_os)", "- v_os)", "offset"),
        ("(V(n_int) - v_mid) / r_int", "(V(n_int) - V(vee)) / r_int", "offset"),
        ("i_max = sr * c_comp", "i_max = 2.0 * sr * c_comp", "slew rate up"),
        ("2.0 * `M_PI * gbw", "gbw", "bandwidth"),
        ("r_int = aol / g_m", "r_int = 0.5 * aol / g_m", "open loop: gain"),
        ("V(vcc) - v_drop", "V(vcc)", "limit"),
    ];
    for (from, to, row) in faults {
        let mut models = Models::right();
        models.opamp = faulty(OPAMP, from, to);
        let report = check_opamp(&models);
        assert!(report.iter().any(|line| line.contains(row)), "{to}: {report:?}");
    }
}

/// Such a limit gives the right voltage, but the capacitor goes on charging, and the way back is long.
#[test]
fn a_limit_behind_the_capacitor_is_found() {
    let output = "i_out = (V(n_int) - V(out)) / r_out";
    let limited = "i_out = (V(n_int) - v_over - V(out)) / r_out";
    let opamp = faulty(OPAMP, "I(n_int) <+ i_max * v_over / 10.0m;", "");
    let models = Models { opamp: faulty(&opamp, output, limited), ..Models::right() };
    let report = check_opamp(&models);
    assert!(report.len() == 1 && report[0].contains("recovery"), "{report:?}");
}

/// One conversion: the voltage when the switch opened, in LSB, and the code.
type Sample = (f64, usize);

/// What the test bench of the converter has found.
struct Conversions {
    bits: u32,
    ramp: Vec<Sample>,
    sine: Vec<Sample>,
    /// Whether the bench says that all errors are within its limit.
    has_passed: bool,
}

impl Conversions {
    fn run(models: &Models, bits: u32, parameters: &str) -> Self {
        let place = "N1 tb_sar_adc_10b";
        let deck = faulty(
            CONVERTER_DECK,
            &format!("{place}\n"),
            &format!("{place} N_BITS={bits} SHOW=1 {parameters}\n"),
        );
        let [outcome] = &models.run(&deck)[..] else { panic!("one analysis") };
        assert!(outcome.error.is_none(), "{:?}", outcome.error);
        let has_passed = outcome.texts.iter().any(|text| text.contains("PASS"));
        let has_failed = outcome.warnings.iter().any(|warning| warning.is_failure());
        assert!(has_passed != has_failed, "{:?}", outcome.warnings);
        let lsb = 3.3 / f64::from(1 << bits);
        let samples = |phase: &str| {
            let lines = outcome.texts.iter().filter_map(|text| text.split_once(phase));
            let sample = |(_, line): (&str, &str)| {
                let fields: Vec<&str> = line.trim().split(',').collect();
                (fields[1].parse::<f64>().unwrap() / lsb, fields[3].parse().unwrap())
            };
            lines.map(sample).collect()
        };
        Self { bits, ramp: samples("RAMP,"), sine: samples("SINE,"), has_passed }
    }

    /// The largest error in LSB, measured from the middle of the code.
    fn worst(samples: &[Sample]) -> f64 {
        samples.iter().map(|(input, code)| (*code as f64 + 0.5 - input).abs()).fold(0.0, f64::max)
    }

    /// The effective number of bits of the sine, which has so many cycles in the record. It is
    /// the energy in one frequency beside all of the rest.
    fn effective_bits(&self, cycles: usize) -> f64 {
        let count = self.sine.len() as f64;
        let codes = || self.sine.iter().map(|(_, code)| *code as f64);
        let mean = codes().sum::<f64>() / count;
        let [mut cosine, mut sine] = [0.0; 2];
        for (index, code) in codes().enumerate() {
            let angle = TAU * (index * cycles) as f64 / count;
            cosine += code * angle.cos();
            sine += code * angle.sin();
        }
        let signal = 2.0 * (cosine * cosine + sine * sine) / count;
        let all: f64 = codes().map(|code| (code - mean) * (code - mean)).sum();
        (10.0 * (signal / (all - signal)).log10() - 1.76) / 6.02
    }

    /// DNL and INL from the ramp, without the codes at the ends.
    fn linearity(&self) -> Vec<[f64; 2]> {
        let mut hits = vec![0.0; 1 << self.bits];
        self.ramp.iter().for_each(|(_, code)| hits[*code] += 1.0);
        let inner = &hits[1..hits.len() - 1];
        let mean = inner.iter().sum::<f64>() / inner.len() as f64;
        let mut sum = 0.0;
        let step = |hits: &f64| {
            let width = hits / mean - 1.0;
            sum += width;
            [width, sum]
        };
        inner.iter().map(step).collect()
    }
}

/// The search by hand: the largest bits first, with weights that differ as those of the model.
fn search(input: f64, bits: u32, sigma: f64) -> usize {
    let mut seed = 42;
    let weight = |bit: u32| {
        let (error, next) = Distribution::Normal.standard(seed, 0.0);
        seed = next;
        f64::from(1 << bit) * (1.0 + sigma * error)
    };
    let weights: Vec<f64> = (0..bits).map(weight).collect();
    let (mut sum, mut code) = (0.0, 0);
    for (bit, weight) in weights.iter().enumerate().rev() {
        if input >= sum + weight {
            sum += weight;
            code += 1 << bit;
        }
    }
    code
}

const CONVERTER_ROWS: [&str; 6] =
    ["ideal", "8 bits", "mismatch", "fast sine", "leaking switch", "linearity"];

/// One row of the table for the converter.
fn check_converter(models: &Models, row: &str) -> Vec<String> {
    let mut report = Report::default();
    let run = |bits, parameters| Conversions::run(models, bits, parameters);
    let mut errors = |found: &Conversions, ramp: f64, sine: f64| {
        report.check(&format!("{row}: ramp"), Conversions::worst(&found.ramp), ramp, 0.01);
        report.check(&format!("{row}: sine"), Conversions::worst(&found.sine), sine, 0.01);
    };
    // A sine of 98 % of the range has 0.03 bits less than the full one.
    match row {
        "ideal" => {
            let found = run(10, "N_RAMP=64");
            errors(&found, 0.5, 0.492);
            report.check("ideal: bits", found.effective_bits(7), 9.97, 0.006);
            report.check("ideal: pass", f64::from(found.has_passed), 1.0, 0.0);
        }
        "8 bits" => {
            let found = run(8, "N_RAMP=64 N_SINE=64");
            errors(&found, 0.5, 0.484);
            report.check("8 bits: bits", found.effective_bits(7), 7.97, 0.006);
        }
        "mismatch" => {
            let found = run(10, "SIGMA=0.002 N_RAMP=64");
            errors(&found, 1.408, 1.298);
            report.check("mismatch: bits", found.effective_bits(7), 9.66, 1e-3);
            report.check("mismatch: pass", f64::from(found.has_passed), 0.0, 0.0);
            // The slow sine moves by less than 0.1 LSB while the switch opens.
            let is_wrong = |(input, code): &&Sample| {
                [-0.1, 0.1].iter().all(|shift| search(input + shift, 10, 0.002) != *code)
            };
            let wrong = found.ramp.iter().chain(&found.sine).filter(is_wrong).count();
            report.check("mismatch: codes that differ", wrong as f64, 0.0, 0.0);
        }
        "fast sine" => {
            let found = run(10, "CYCLES=101 N_RAMP=1");
            let sine = Conversions::worst(&found.sine);
            report.check("fast sine: sine", sine, 0.673, 0.01);
            report.check("fast sine: bits", found.effective_bits(101), 10.04, 1e-3);
        }
        "leaking switch" => {
            let found = run(10, "CYCLES=101 R_OFF=10meg N_RAMP=1");
            let sine = Conversions::worst(&found.sine);
            report.check("leaking switch: sine", sine, 10.54, 0.01);
            report.check("leaking switch: bits", found.effective_bits(101), 7.56, 1e-3);
        }
        "linearity" => {
            // Eight samples for each code. The search by hand has a thousand.
            let found = run(5, "SIGMA=0.04 N_RAMP=256 N_SINE=2");
            let fine = (0..32_000).map(|index| f64::from(index) / 1000.0);
            let ramp = fine.map(|input| (input, search(input, 5, 0.04))).collect();
            let exact = Conversions { bits: 5, ramp, sine: Vec::new(), has_passed: true };
            for (code, (found, exact)) in
                found.linearity().iter().zip(exact.linearity()).enumerate()
            {
                for (what, found, exact) in
                    [("DNL", found[0], exact[0]), ("INL", found[1], exact[1])]
                {
                    let is_near = (found - exact).abs() < 0.2;
                    report.check(
                        &format!("linearity: {what} {code}"),
                        f64::from(is_near),
                        1.0,
                        0.0,
                    );
                }
            }
            let largest = exact.linearity().iter().map(|[dnl, _]| dnl.abs()).fold(0.0, f64::max);
            assert!(largest > 0.3, "nothing to find: {largest}");
        }
        other => panic!("{other}"),
    }
    report.0
}

#[test]
fn the_converter_does_what_the_table_says() {
    for row in CONVERTER_ROWS {
        assert_eq!(check_converter(&Models::right(), row), [""; 0]);
    }
}

/// Neither the longest ramp that the analysis in Python asks for nor its sine is cut off silently.
#[test]
fn the_netlist_of_the_converter_has_time_for_every_record() {
    let stop = CONVERTER_DECK.lines().find_map(|line| line.strip_prefix(".tran 100n ")).unwrap();
    let stop: f64 = stop.replace('m', "e-3").parse().unwrap();
    let conversions = f64::from(8 * (1 << 16) + 256);
    assert!(stop > conversions * f64::from(16 + 2) * 50e-9, "{stop}");
}

#[test]
fn faults_of_the_converter_are_found() {
    let faults = [
        ("+ v_os >= 0.0", "+ v_os >= -2m", "8 bits"),
        ("1.0 / r_on : 1.0 / r_off", "1.0 / r_off : 1.0 / r_on", "8 bits"),
        ("{sar_reg[N_BITS-1:1], keep}", "sar_reg", "8 bits"),
        ("V(vref, gnd) / (1 << N_BITS)", "V(vref, gnd) / 1024", "8 bits"),
        ("rng_seed = seed", "rng_seed = seed + 1", "mismatch"),
        ("0.0, tr_sw, tf_sw", "0.0, tr_sw, 0.1 * tf_sw", "fast sine"),
        (": 1.0 / r_off", ": 0.0", "leaking switch"),
        ("code_sum + bit_w[k]", "code_sum + (1 << k)", "linearity"),
    ];
    for (from, to, row) in faults {
        let models = Models { converter: faulty(CONVERTER, from, to), ..Models::right() };
        let report = check_converter(&models, row);
        assert!(!report.is_empty(), "{to} is not found by {row}");
    }
}

/// The filter of the PLL in most tests. It settles five times faster than that of the example, as the first
/// capacitor is smaller.
const FAST: &str = "C1_LP=200p C2_LP=20p";
/// The same loop around a VCO of 40 instead of 100 MHz, which needs fewer time steps. The gain of the VCO over the
/// divider stays, and so do all voltages.
const SLOW_VCO: &str = "DIV_N=4 F_FREE=32meg K_VCO=8meg";
// The reference, the divider, the current of the pump and the gain of the VCO, in Hz/V.
const REFERENCE: f64 = 10e6;
const DIVIDER: f64 = 4.0;
const PUMP: f64 = 100e-6;
const GAIN: f64 = 8e6;

fn column(outcome: &AnalysisOutcome, name: &str) -> Vec<f64> {
    let table = &outcome.tables[0];
    let place = table.info.variables.iter().position(|variable| variable.name == name).unwrap();
    table.columns[place].clone()
}

/// What the test bench of the PLL reports before and after the step of its reference.
struct Lock {
    /// Frequency in MHz, control voltage in V and phase error in ns.
    settled: Vec<[f64; 3]>,
    /// The times from the steps to the locks, in us.
    times: Vec<f64>,
    has_passed: bool,
    /// Time, control voltage and voltage of the first capacitor.
    waves: [Vec<f64>; 3],
}

impl Lock {
    fn run(models: &Models, parameters: &str) -> Self {
        let place = "N1 tb_pll_cp_intn";
        let deck =
            faulty(PLL_DECK, &format!("{place}\n"), &format!("{place} TRACE=0 {parameters}\n"));
        let [outcome] = &models.run(&deck)[..] else { panic!("one analysis") };
        assert!(outcome.error.is_none(), "{:?}", outcome.error);
        let has_passed = outcome.texts.iter().any(|text| text.contains("PASS"));
        let has_failed = outcome.warnings.iter().any(|warning| warning.is_failure());
        assert!(has_passed != has_failed, "{:?}", outcome.warnings);
        let after = |text: &str, name: &str| -> Option<f64> {
            text.split_once(name)?.1.split_whitespace().next()?.parse().ok()
        };
        let settled = |text: &String| {
            let names = ["f_out = ", "vctrl = ", "phase error "].map(|name| after(text, name));
            let [Some(frequency), Some(voltage), Some(error)] = names else { return None };
            Some([frequency, voltage, error])
        };
        Self {
            settled: outcome.texts.iter().filter_map(settled).collect(),
            times: outcome.texts.iter().filter_map(|text| after(text, "locked ")).collect(),
            has_passed,
            waves: ["time", "v(n1#vctrl)", "v(n1#dut.n_lp)"].map(|name| column(outcome, name)),
        }
    }

    /// The course of the voltage at the first capacitor after a step of the reference by 1 %, as a share of its
    /// whole change. The bench waits for `settle` seconds, and the first edge at the new rate comes 301 ns later.
    fn response(&self, settle: f64, change: f64) -> Vec<[f64; 2]> {
        let [times, _, voltages] = &self.waves;
        let start = times.partition_point(|time| *time < settle + 301e-9);
        let (begin, from) = (times[start], voltages[start]);
        let points = times[start..].iter().zip(&voltages[start..]);
        points.map(|(time, voltage)| [time - begin, (voltage - from) / change]).collect()
    }
}

const PLL_ROWS: [&str; 3] = ["lock", "divider", "out of range"];

/// One row of the table for the PLL.
fn check_pll(models: &Models, row: &str) -> Vec<String> {
    let mut report = Report::default();
    let run = |parameters: &str| Lock::run(models, &format!("{FAST} {parameters}"));
    let mut settled = |found: &Lock| {
        for (step, (values, expected)) in
            found.settled.iter().zip([[100.0, 2.65], [101.0, 2.7]]).enumerate()
        {
            report.check(&format!("{row} {step}: frequency"), values[0], expected[0], 1e-4);
            report.check(&format!("{row} {step}: voltage"), values[1], expected[1], 4e-3);
            report.check(&format!("{row} {step}: phase error"), values[2], 0.0, 0.05);
        }
        report.check(&format!("{row}: steps"), found.settled.len() as f64, 2.0, 0.0);
        report.check(&format!("{row}: pass"), found.has_passed.into(), 1.0, 0.0);
    };
    match row {
        "lock" => {
            // The netlist recommends these values.
            assert!(PLL_DECK.contains(&format!("{FAST} T_SETTLE=20u")));
            settled(&run("T_SETTLE=20u"));
        }
        // Twice the current makes up for the divider.
        "divider" => settled(&run("T_SETTLE=20u DIV_N=20 F_REF=5meg I_CP=200u")),
        "out of range" => {
            let found = run("T_SETTLE=15u F_REF=12meg");
            report.check("out of range: pass", found.has_passed.into(), 0.0, 0.0);
            report.check("out of range: locks", found.times.len() as f64, 0.0, 0.0);
            report.check("out of range: end", *found.waves[0].last().unwrap(), 30.3e-6, 0.01);
            let highest = found.waves[1].iter().copied().fold(0.0, f64::max);
            report.check("out of range: voltage", highest, 3.275, 0.0076);
            for values in found.settled {
                report.check("out of range: frequency", values[0], 113.0, 3e-3);
            }
        }
        other => panic!("{other}"),
    }
    report.0
}

#[test]
fn the_pll_does_what_the_table_says() {
    for row in PLL_ROWS {
        assert_eq!(check_pll(&Models::right(), row), [""; 0]);
    }
}

#[test]
fn faults_of_the_pll_are_found() {
    let faults = [
        // The detector is never reset, and both currents stay on.
        ("(up & dn) | !rst_n", "!rst_n"),
        ("<+ i_up - i_dn", "<+ i_dn - i_up"),
        ("div_cnt >= DIV_N - 1", "div_cnt >= DIV_N"),
        ("<+ i_up - i_dn", "<+ i_up - i_dn - 2u"),
        ("V(vctrl, n_lp) / r_lp", "V(vctrl, n_lp)"),
        // The output stays low, and no divided clock comes to measure.
        ("+1)) out_clk = 1'b1;", "+1)) out_clk = 1'b0;"),
    ];
    let has_passed = |pll: String| {
        let models = Models { pll, ..Models::right() };
        Lock::run(&models, &format!("{FAST} {SLOW_VCO} T_SETTLE=18u")).has_passed
    };
    assert!(has_passed(PLL.to_owned()));
    for (from, to) in faults {
        assert!(!has_passed(faulty(PLL, from, to)), "the bench does not find {to}");
    }
}

/// The time step follows the phase of the VCO, so the model may leave out what other simulators need.
#[test]
fn the_pll_locks_without_a_bound_for_the_time_step() {
    let bound = "$bound_step(0.1 / f_vco);";
    let models = Models { pll: faulty(PLL, bound, ""), ..Models::right() };
    let [with, without] = [&Models::right(), &models]
        .map(|models| Lock::run(models, &format!("{FAST} {SLOW_VCO} T_SETTLE=18u")));
    assert!(without.has_passed && with.settled == without.settled, "{:?}", without.settled);
}

/// The linear loop after a step of the reference by one percent: time, the phase error in periods, and the voltage
/// of the first capacitor as a share of its whole change. The detector counts as a current that is
/// proportional to the phase error at every time.
fn linear_loop([r, c1, c2]: [f64; 3], stop: f64) -> Vec<[f64; 3]> {
    let slope = |[phase, control, first]: [f64; 3]| {
        let through = (control - first) / r;
        [1.0 - GAIN / DIVIDER * control, (PUMP * phase - through) / c2, through / c1]
    };
    // The phase error in periods and the voltages, for a step of 1 Hz.
    let mut state = [0.0; 3];
    let step = 1e-9;
    let count = (stop / step) as usize;
    let mut course = Vec::with_capacity(count);
    for index in 0..count {
        let phase = 0.01 * REFERENCE * state[0];
        course.push([index as f64 * step, phase, state[2] * GAIN / DIVIDER]);
        let moved = |by: f64, slope: [f64; 3]| std::array::from_fn(|at| state[at] + by * slope[at]);
        let a = slope(state);
        let b = slope(moved(step / 2.0, a));
        let c = slope(moved(step / 2.0, b));
        let d = slope(moved(step, c));
        state = std::array::from_fn(|at| {
            state[at] + step / 6.0 * (a[at] + 2.0 * (b[at] + c[at]) + d[at])
        });
    }
    course
}

/// The change of the control voltage for one percent of the reference.
const CHANGE: f64 = 0.01 * REFERENCE * DIVIDER / GAIN;

/// How high the voltage of the first capacitor goes beyond its new value, and when. Without the second
/// capacitor these are `exp(-pi z / sqrt(1 - z^2))` and `pi / (w sqrt(1 - z^2))`, with the natural
/// frequency `w = sqrt(I K / (N C))` and the damping `z = w R C / 2`.
#[test]
fn the_loop_has_the_natural_frequency_and_the_damping_of_the_formulas() {
    let c1 = 200e-12;
    let natural = (PUMP * GAIN / (DIVIDER * c1)).sqrt();
    for r in [2.5e3, 5e3] {
        let damping = natural * r * c1 / 2.0;
        let root = (1.0 - damping * damping).sqrt();
        let settle = if r < 3e3 { 32e-6 } else { 16e-6 };
        let parameters =
            format!("{SLOW_VCO} R_LP={r} C1_LP={c1} C2_LP=1p T_SETTLE={settle} V_START=2.65");
        let found = Lock::run(&Models::right(), &parameters).response(settle, CHANGE);
        let [time, height] = found
            .into_iter()
            .fold([0.0; 2], |top, point| if point[1] > top[1] { point } else { top });
        let overshoot = (-std::f64::consts::PI * damping / root).exp();
        let peak = std::f64::consts::PI / (natural * root);
        assert!((height - 1.0 - overshoot).abs() < 0.01, "{r}: {height} and not 1 + {overshoot}");
        assert!((time / peak - 1.0).abs() < 0.03, "{r}: {time} and not {peak}");
    }
}

/// With both capacitors, the course stays within one percent of the step from the linear loop, and the lock comes
/// within four periods of the reference of the time that this loop gives: 20 periods after the error is small enough
/// for the bench.
#[test]
fn a_small_step_follows_the_linear_loop() {
    let settle = 20e-6;
    let found = Lock::run(&Models::right(), &format!("{FAST} {SLOW_VCO} T_SETTLE={settle}"));
    let linear = linear_loop([10e3, 200e-12, 20e-12], settle);
    let mut worst: f64 = 0.0;
    for [time, value] in found.response(settle, CHANGE) {
        if let Some([_, _, expected]) = linear.get((time / 1e-9).round() as usize) {
            worst = worst.max((value - expected).abs());
        }
    }
    assert!(worst < 0.01, "{worst}");

    // The limits of the bench: 0.01 periods, and 0.001 for the frequency, which is the change of the phase over
    // one period.
    let period = 99;
    let is_off = |at: usize| {
        let phase = linear[at][1];
        phase.abs() > 0.01 || (phase - linear[at - period][1]).abs() > 0.001
    };
    let last = (period..linear.len()).rev().find(|at| is_off(*at)).unwrap();
    let expected = 0.301 + linear[last][0] * 1e6 + 20.0 / (1.01 * REFERENCE) * 1e6;
    let time = found.times[1];
    assert!((time - expected).abs() < 0.4, "locked after {time} us and not {expected} us");
}

/// Beyond `w^2 = w_ref^2 / (pi (w_ref R C + pi))` a loop that acts once in each period of the reference
/// swings up, although the linear one is stable: F. M. Gardner, "Charge-Pump Phase-Lock Loops", IEEE
/// Transactions on Communications 28 (1980). For this filter that is a gain of the VCO of 78 MHz/V.
#[test]
fn a_loop_that_is_too_fast_for_its_reference_does_not_settle() {
    let (r, c1) = (10e3, 200e-12);
    let reference = TAU * REFERENCE;
    let square = reference * reference
        / (std::f64::consts::PI * (reference * r * c1 + std::f64::consts::PI));
    let limit = square * DIVIDER * c1 / PUMP;
    assert!((limit / 78.04e6 - 1.0).abs() < 1e-3, "{limit}");
    let error = |share: f64| {
        let gain = share * limit;
        let parameters =
            format!("DIV_N=4 F_FREE=32meg K_VCO={gain} C1_LP={c1} C2_LP=1p T_SETTLE=12u");
        Lock::run(&Models::right(), &parameters).settled[1][2].abs()
    };
    let [below, above] = [0.95, 1.1].map(error);
    assert!(below < 0.02 && above > 0.5, "{below} ns below and {above} ns above");
}

/// A reference whose frequency goes up and down by 0.2 %.
const WOBBLE: &str = r#"`timescale 1ns/1ps
`include "disciplines.vams"
`include "pll_cp_intn.vams"
module wobble;
    parameter real f_mod = 100k, r = 10k;
    electrical vctrl, gnd;
    ground gnd;
    reg clk, rst_n;
    wire out;
    pll_cp_intn #(.DIV_N(4), .f_free(32M), .k_vco(8M), .r_lp(r), .c1_lp(200p), .c2_lp(20p),
        .v_start(2.65)) dut(.ref_clk(clk), .rst_n(rst_n), .out_clk(out), .vctrl(vctrl), .gnd(gnd));
    initial begin
        clk = 0;
        rst_n = 0;
        #50 rst_n = 1;
        forever #(50.0 / (1.0 + 0.002 * sin(6.283185307179586 * f_mod * $abstime))) clk = ~clk;
    end
endmodule
"#;

/// Where the gain of the open loop is 1, the closed loop passes a modulation of the reference with
/// `1 / (2 sin(m / 2))`, where `m` is the phase margin. The bandwidths are a 35th and a 53rd of the
/// reference, slow enough for the average to hold.
#[test]
fn the_loop_has_the_phase_margin_of_the_formula() {
    let (c1, c2) = (200e-12, 20e-12);
    for (r, expected) in [(10e3, 56.4), (5e3, 43.7)] {
        let series: f64 = r * c1 * c2 / (c1 + c2);
        let gain = |w: f64| {
            let zero = (1.0_f64).hypot(w * r * c1) / (1.0_f64).hypot(w * series);
            PUMP * GAIN / DIVIDER / (c1 + c2) / (w * w) * zero
        };
        // The gain falls with the frequency.
        let (mut low, mut high): (f64, f64) = (1e4, 1e8);
        for _ in 0..60 {
            let middle = (low * high).sqrt();
            if gain(middle) > 1.0 { low = middle } else { high = middle }
        }
        let margin = (low * r * c1).atan() - (low * series).atan();
        assert!((margin.to_degrees() - expected).abs() < 0.1, "{}", margin.to_degrees());

        let frequency = low / TAU;
        let (start, stop) = (20e-6, 20e-6 + 8.0 / frequency);
        let deck = format!(
            "x\n.hdl \"wobble.vams\"\nN1 wobble f_mod={frequency} r={r}\n.tran 100n {stop}\n\
             .save v(n1#vctrl)\n.end\n"
        );
        let outcomes = Models::right().run(&deck);
        assert!(outcomes[0].error.is_none(), "{:?}", outcomes[0].error);
        let [times, voltages] = ["time", "v(n1#vctrl)"].map(|name| column(&outcomes[0], name));
        let from = times.partition_point(|time| *time < start);
        let [cosine, sine] = [f64::cos, f64::sin].map(|wave| {
            let part = |at: usize| (voltages[at] - 2.65) * wave(low * times[at]);
            let area = |at: usize| (times[at] - times[at - 1]) * (part(at) + part(at - 1)) / 2.0;
            (from + 1..times.len()).map(area).sum::<f64>()
        });
        let swing = 2.0 / (stop - start) * cosine.hypot(sine);
        let passed = swing * GAIN / (0.002 * REFERENCE * DIVIDER);
        let found = 2.0 * (0.5 / passed).asin();
        assert!((found - margin).to_degrees().abs() < 1.0, "{} degrees", found.to_degrees());
    }
}

/// In each period the pump puts back what the leakage has taken away: 1 uA per volt over 100 uA, of a period of
/// the reference. So long the divided clock is late, and the control voltage jumps by the charge over the second
/// capacitor.
#[test]
fn a_leakage_makes_a_ripple() {
    let found = Lock::run(&Models::right(), &format!("{FAST} {SLOW_VCO} T_SETTLE=20u R_LEAK=1meg"));
    let late = 2.7e-6 / PUMP / (1.01 * REFERENCE) * 1e9;
    assert!((found.settled[1][2] - late).abs() < 0.02, "{:?} and not {late} ns", found.settled[1]);
    assert!(!found.has_passed);
    let [times, voltages, _] = &found.waves;
    let last = &voltages[times.partition_point(|time| *time < 39.8e-6)..];
    let [low, high] =
        [f64::min, f64::max].map(|choose| last.iter().copied().reduce(choose).unwrap());
    let charge = 2.7e-6 / (1.01 * REFERENCE);
    let ripple = charge / 20e-12;
    assert!(((high - low) / ripple - 1.0).abs() < 0.05, "{} and not {ripple}", high - low);
}
