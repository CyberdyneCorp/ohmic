//! The timer 555 and the op-amp 741 of the examples do what the formulas of their circuits say, and
//! a fault in one of the models does not stay hidden.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::collections::BTreeMap;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_session::{AnalysisOutcome, BatchSettings, LoadContext, NetlistFiles, Session};

const TIMER: &str = include_str!("../../../examples/timer555.va");
const MIXED_TIMER: &str = include_str!("../../../examples/timer555_ams.vams");
const BENCH: &str = include_str!("../../../examples/tb_timer555_ams.vams");
const OPAMP: &str = include_str!("../../../examples/opamp741.va");

const ASTABLE: &str = include_str!("../../../examples/timer555_astable.cir");
const ONE_SHOT: &str = include_str!("../../../examples/timer555_oneshot.cir");
const RESET: &str = include_str!("../../../examples/timer555_reset.cir");
const PRIORITY: &str = include_str!("../../../examples/timer555_priority.cir");
const BENCH_DECK: &str = include_str!("../../../examples/timer555_bench.cir");
const AMPLIFIER: &str = include_str!("../../../examples/opamp741_amplifier.cir");
const RECOVERY: &str = include_str!("../../../examples/opamp741_recovery.cir");
const OPEN_LOOP: &str = include_str!("../../../examples/opamp741_open_loop.cir");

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
}

impl Models {
    fn right() -> Self {
        let [timer, mixed_timer, opamp] = [TIMER, MIXED_TIMER, OPAMP].map(str::to_owned);
        Self { timer, mixed_timer, opamp }
    }

    fn run(&self, deck: &str) -> Vec<AnalysisOutcome> {
        let files = [
            ("timer555.va", &self.timer[..]),
            ("timer555_ams.vams", &self.mixed_timer),
            ("tb_timer555_ams.vams", BENCH),
            ("opamp741.va", &self.opamp),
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
