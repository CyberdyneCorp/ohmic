//! Circuits that run in slices beside another program, which sets sources and reads voltages.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::collections::BTreeMap;
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::{CancelToken, SimWarning};
use ohmic_results::{MemorySink, Observer, Progress, Run, Signal, Table, interpolate};
use ohmic_session::{
    AfterStep, DeviceSetting, LoadContext, NetlistFiles, PausedTransient, Pauses, Session,
    Variation,
};

const COUNTER: &str = "`timescale 1us/1us
module counter(input clk, output reg [1:0] q);
    initial q = 0;
    always @(posedge clk) begin
        q <= q + 1;
        $display(\"%0d\", $time);
    end
endmodule
";

/// Says the same at every point.
const COMPLAINER: &str = "`include \"disciplines.vams\"
module complainer(p, n);
    inout p, n;
    electrical p, n;
    analog begin
        if (V(p, n) > 1) $warning(\"again\");
        I(p, n) <+ V(p, n) / 1k;
    end
endmodule
";

#[derive(Debug)]
struct Memory(BTreeMap<PathBuf, &'static str>);

impl NetlistFiles for Memory {
    fn locate(&self, path: &Path) -> std::io::Result<PathBuf> {
        let is_known = self.0.contains_key(path);
        is_known.then(|| path.to_owned()).ok_or_else(|| Error::from(ErrorKind::NotFound))
    }
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        Ok(self.0[path].as_bytes().to_vec())
    }
}

fn load(body: &str) -> Session {
    let files = Arc::new(Memory(BTreeMap::from([
        ("counter.v".into(), COUNTER),
        ("complainer.va".into(), COMPLAINER),
    ])));
    let context = LoadContext { files, ..LoadContext::default() };
    let text = format!("test\n{body}\n.end\n");
    let (session, loaded) = Session::parse_in("test.cir".into(), text, &[], context);
    session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics))
}

/// An analysis in slices, and all its rows in one table.
struct Slices {
    session: Session,
    waiting: Option<PausedTransient>,
    rows: Option<Table>,
    warnings: Heard,
}

/// Keeps every warning, however often it comes.
#[derive(Default)]
struct Heard(Vec<SimWarning>);

impl Observer for Heard {
    fn progress(&mut self, _: &Progress) {}
    fn warning(&mut self, warning: &SimWarning) {
        self.0.push(warning.clone());
    }
}

impl Slices {
    fn new(body: &str) -> Self {
        let session = load(body);
        Self { session, waiting: None, rows: None, warnings: Heard::default() }
    }

    fn go(&mut self, pauses: &mut Pauses<'_>) -> bool {
        let analysis = self.session.analyses()[0].clone();
        let (mut sink, cancel) = (MemorySink::default(), CancelToken::default());
        let mut run = Run { sink: &mut sink, observer: &mut self.warnings, cancel: &cancel };
        self.waiting = match self.waiting.take() {
            None => self.session.begin_transient(&analysis, pauses, &mut run),
            Some(waiting) => {
                self.session.resume_transient(&analysis, (waiting, false), pauses, &mut run)
            }
        }
        .unwrap();
        let table = sink.into_tables().remove(0);
        match &mut self.rows {
            None => self.rows = Some(table),
            Some(rows) => {
                rows.columns.iter_mut().zip(table.columns).for_each(|(all, new)| all.extend(new));
            }
        }
        self.waiting.is_some()
    }

    fn go_until(&mut self, until: f64) -> bool {
        self.go(&mut Pauses { until: Some(until), ..Pauses::default() })
    }

    fn value(&self, name: &str) -> f64 {
        self.session.value(self.waiting.as_ref().unwrap(), name).unwrap()
    }

    fn column(&self, name: &str) -> Vec<f64> {
        let table = self.rows.as_ref().unwrap();
        Signal::resolve(&table.info, name).unwrap().values(table)
    }
}

fn whole(body: &str) -> Slices {
    let mut slices = Slices::new(body);
    assert!(!slices.go(&mut Pauses::default()));
    slices
}

/// The largest distance of a waveform to that of `other`, at the rows of the former.
fn distance(one: &Slices, other: &Slices, name: &str) -> f64 {
    let (times, values) = (other.column("time"), other.column(name));
    let between = |time: f64| interpolate(&times, &values, time).unwrap();
    let rows = one.column("time").into_iter().zip(one.column(name));
    rows.map(|(time, value)| (value - between(time)).abs()).fold(0.0, f64::max)
}

/// The corners of a pin that changes its level at these times, within 1 us.
fn edges(changes: &[f64]) -> Vec<(f64, f64)> {
    let levels = changes.iter().enumerate();
    levels
        .flat_map(|(at, &time)| {
            let level = if at % 2 == 0 { 5.0 } else { 0.0 };
            [(time, 5.0 - level), (time + 1e-6, level)]
        })
        .collect()
}

const CHANGES: [f64; 7] = [0.5e-3, 2e-3, 3.1e-3, 3.4e-3, 5.9995e-3, 7.7e-3, 12.3e-3];

/// Runs a circuit until 20 ms in one go, with the changes of a pin in the netlist, and in slices,
/// for each of which only the changes inside are known.
fn compare(circuit: &str, resistance: f64, slice: f64) -> [Slices; 2] {
    let points = edges(&CHANGES);
    let list: Vec<String> =
        points.iter().map(|(time, value)| format!("{time:e} {value}")).collect();
    let known = whole(&format!(
        "Vpin pin# 0 pwl(0 0 {})\nRpin pin# pin {resistance}\n{circuit}",
        list.join(" ")
    ));
    let mut slices = Slices::new(&format!("Vpin pin 0 external rser={resistance}\n{circuit}"));
    let count = (20e-3 / slice).round() as u32;
    for index in 1..=count {
        let [from, until] = [index - 1, index].map(|index| f64::from(index) * slice);
        // An edge is known with its end, which may be in the next slice.
        let is_inside = |edge: &&[(f64, f64)]| edge[0].0 >= from && edge[0].0 < until;
        let inside = points.chunks(2).filter(is_inside).collect::<Vec<_>>().concat();
        slices.session.drive("vpin", &inside).unwrap();
        assert_eq!(slices.go_until(until), index < count);
        if let Some(waiting) = &slices.waiting {
            assert_eq!(waiting.time(), until);
            assert_eq!(slices.value("v(pin)"), *slices.column("v(pin)").last().unwrap());
        }
    }
    let times = slices.column("time");
    for (corner, _) in points {
        // The end of a slice, a multiple of its length, may be the same but for rounding.
        assert!(times.iter().any(|time| (time - corner).abs() < 1e-17), "{corner} is no point");
    }
    [known, slices]
}

/// The tolerances are absolute, for a pin of 5 V.
#[test]
fn slices_of_an_analog_circuit_give_what_one_run_gives() {
    for (circuit, tolerance) in [
        ("R1 pin out 10k\nC1 out 0 1u\n.tran 10u 20m", 1e-4),
        ("R1 pin a 100\nL1 a out 10m\nC1 out 0 1u\n.tran 5u 20m", 5e-3),
        (
            "R1 pin a 1k\nD1 a out dm\nC1 out 0 1u\nR2 out 0 5k\n.model dm d(is=1e-14 cjo=5p)\n\
             .tran 10u 20m",
            5e-3,
        ),
    ] {
        for slice in [2e-3, 0.1e-3] {
            let [known, slices] = compare(circuit, 30.0, slice);
            for name in ["v(pin)", "v(out)"] {
                let found = distance(&slices, &known, name);
                assert!(found < tolerance, "{name} differs by {found} V in\n{circuit}");
            }
        }
    }
}

#[test]
fn slices_of_a_verilog_module_give_what_one_run_gives() {
    let circuit = ".hdl \"counter.v\"\nN1 pin [q1 q0] counter\nR1 q0 sum 10k\nR2 q1 sum 5k\n\
                   C1 sum 0 10n\n.tran 10u 20m";
    for slice in [2e-3, 0.1e-3] {
        let [known, slices] = compare(circuit, 30.0, slice);
        assert_eq!(slices.column("v(q0)").last(), known.column("v(q0)").last());
        for name in ["v(q0)", "v(q1)"] {
            assert_eq!(rises(&slices, name), rises(&known, name));
            assert!(!rises(&known, name).is_empty());
        }
        let found = distance(&slices, &known, "v(sum)");
        assert!(found < 10e-3, "{found} V");
    }
}

/// The times at which a signal rises through its middle, in tenths of a microsecond.
fn rises(slices: &Slices, name: &str) -> Vec<i64> {
    let (times, values) = (slices.column("time"), slices.column(name));
    let high = values.iter().fold(0.0, |high: f64, value| high.max(*value));
    let pairs = values.windows(2).zip(&times[1..]);
    let rising = pairs.filter(|(pair, _)| pair[0] < high / 2.0 && pair[1] >= high / 2.0);
    rising.map(|(_, time)| (time * 1e7).round() as i64).collect()
}

/// As in one run, where the same warning comes once.
#[test]
fn a_warning_is_not_repeated_in_every_slice() {
    let circuit = ".hdl \"complainer.va\"\nV1 a 0 pulse(0 5 1u 1u 1u 0.4m 1m)\n\
                   N1 a 0 loud\n.model loud complainer\n.tran 10u 10m";
    let known = whole(circuit).warnings.0;
    let mut slices = Slices::new(circuit);
    for until in 0..=10 {
        slices.go_until(f64::from(until) * 1e-3);
    }
    assert_eq!((slices.warnings.0.len(), &slices.warnings.0), (1, &known));
}

/// A pause costs points, but no accuracy.
#[test]
fn a_pause_without_a_change_is_as_accurate() {
    let circuit = "V1 a 0 pwl(0 0 1u 1)\nR1 a out 10k\nC1 out 0 1u ic=0\n.tran 1m 50m";
    let error = |slices: &Slices| {
        let ramp = |t: f64| t - 1e-2 * -(-t / 1e-2).exp_m1();
        let exact = |t: f64| (ramp(t) - ramp((t - 1e-6).max(0.0))) / 1e-6;
        let rows = slices.column("time").into_iter().zip(slices.column("v(out)"));
        rows.map(|(time, value)| (value - exact(time)).abs()).fold(0.0, f64::max)
    };
    let known = error(&whole(circuit));
    for slice in [10e-3, 2e-3, 0.7e-3] {
        let mut slices = Slices::new(circuit);
        let mut index = 0;
        while slices.go_until(f64::from(index) * slice) {
            index += 1;
        }
        let found = error(&slices);
        assert!(found <= known, "slices of {slice} s: {found:e} V, not {known:e} V");
    }
}

/// Neither does a resonance lose energy by them, as it would if each one were a corner, nor does a
/// call that tells nothing count as a change.
#[test]
fn pauses_do_not_damp_a_resonance() {
    let circuit = "I1 0 a pulse(0 1m 0 1n 1n 1u 1)\nV1 b 0 external\nR2 b 0 1k\nL1 a 0 1m\n\
                   C1 a 0 1u\nR1 a 0 100k\n.tran 2u 20m";
    let size = |slices: &Slices| {
        let rows = slices.column("time").into_iter().zip(slices.column("v(a)"));
        rows.filter(|(time, _)| *time > 18e-3).map(|(_, value)| value.abs()).fold(0.0, f64::max)
    };
    let known = size(&whole(circuit));
    let mut slices = Slices::new(circuit);
    for index in 1..=1000 {
        slices.session.drive("v1", &[]).unwrap();
        slices.go_until(f64::from(index) * 20e-6);
    }
    assert!(slices.waiting.is_none());
    assert!((size(&slices) / known - 1.0).abs() < 1e-3, "{} of {known}", size(&slices));
}

#[test]
fn a_program_disconnects_a_pin_and_connects_it_again() {
    let mut slices = Slices::new("Vpin a 0 dc 5 external\nR1 a 0 10k\nC1 a 0 1u\n.tran 10u 100m");
    slices.session.set_resistance("vpin", 0.0).unwrap();
    assert!(slices.go_until(1e-3));
    // Before the first point there is the DC value.
    assert!((slices.value("v(a)") - 5.0).abs() < 1e-9);
    slices.session.set_resistance("vpin", f64::INFINITY).unwrap();
    slices.go_until(11e-3);
    assert!((slices.value("v(a)") - 5.0 * (-1.0f64).exp()).abs() < 1e-3);
    assert!(slices.value("i(vpin)").abs() < 1e-15);
    let begun = slices.value("v(a)");
    slices.session.drive("vpin", &[(11e-3, 3.0)]).unwrap();
    slices.session.set_resistance("vpin", 10e3).unwrap();
    // Now towards 1.5 V with half the time constant.
    slices.go_until(16e-3);
    let expected = 1.5 + (begun - 1.5) * (-1.0f64).exp();
    assert!((slices.value("v(a)") - expected).abs() < 1e-3);
    assert_eq!(slices.warnings.0, []);
}

#[test]
fn current_sources_can_be_external() {
    let mut slices = Slices::new("Iload 0 a external\nR1 a 0 1k\n.tran 10u 10m");
    slices.session.drive("iload", &[(0.0, 1e-3), (1e-3, 1e-3), (1e-3, 2e-3)]).unwrap();
    for (until, expected) in [(0.0, 1.0), (1e-3, 1.0), (2e-3, 2.0)] {
        slices.go_until(until);
        assert!((slices.value("v(a)") - expected).abs() < 1e-9, "{until}");
    }
    assert!(slices.session.set_resistance("iload", 1.0).is_err());
}

/// What a program tells late counts from now on, and what it has told for later stays until it is
/// replaced.
#[test]
fn points_may_be_late_and_early() {
    let mut slices = Slices::new("V1 a 0 external\nR1 a 0 1k\n.tran 10u 10m");
    slices.session.drive("v1", &[(1e-3, 1.0), (4e-3, 4.0), (6e-3, 4.0)]).unwrap();
    slices.go_until(2e-3);
    assert!((slices.value("v(a)") - 2.0).abs() < 1e-9);
    // In the middle of the ramp, which goes on until then.
    slices.session.drive("v1", &[(3e-3, 7.0)]).unwrap();
    slices.go_until(3e-3);
    assert!((slices.value("v(a)") - 3.0).abs() < 1e-9);
    slices.go_until(4e-3);
    assert!((slices.value("v(a)") - 7.0).abs() < 1e-9);
    slices.session.drive("v1", &[(3.5e-3, 9.0)]).unwrap();
    slices.go_until(4.1e-3);
    assert!((slices.value("v(a)") - 9.0).abs() < 1e-9);
}

/// A slice that ends early goes on, with what was told for its rest.
#[test]
fn a_slice_that_takes_too_long_can_go_on() {
    let mut slices = Slices::new("V1 a 0 external\nR1 a b 1k\nC1 b 0 1u\n.tran 10u 10m");
    slices.session.drive("v1", &edges(&[1e-3, 1.9e-3])).unwrap();
    let mut pieces = 0;
    while slices.waiting.as_ref().is_none_or(|waiting| waiting.time() < 2e-3) {
        let mut steps = 0;
        let mut after_step = || {
            steps += 1;
            if steps == 7 { AfterStep::Pause } else { AfterStep::GoOn }
        };
        let after_step = Some(&mut after_step as &mut dyn FnMut() -> AfterStep);
        slices.go(&mut Pauses { until: Some(2e-3), after_step, ..Pauses::default() });
        pieces += 1;
    }
    assert!(pieces > 10);
    let times = slices.column("time");
    for corner in [1e-3, 1.9e-3, 2e-3] {
        assert!(times.contains(&corner), "{corner}");
    }
}

/// The flag of `resume_transient` is false here.
#[test]
fn a_session_knows_what_it_has_changed() {
    let mut slices = Slices::new("V1 a 0 1\nR1 a b 1k\nR2 b 0 1k\nC1 b 0 1n\n.tran 10u 10m");
    slices.go_until(1e-3);
    let (instance, parameter) = ("r2".to_owned(), "r".to_owned());
    slices.session.alter(&DeviceSetting { instance, parameter, value: 3e3 }).unwrap();
    slices.go_until(2e-3);
    assert!((slices.value("v(b)") - 0.75).abs() < 1e-6);
}

#[test]
fn a_session_that_is_compiled_again_keeps_the_values() {
    let mut session = load(".param r=1k\nV1 a 0 external rser=1k\nR1 a 0 {r}\n.tran 10u 1m");
    session.drive("v1", &[(0.0, 4.0)]).unwrap();
    session.set_resistance("v1", 3e3).unwrap();
    let other = session.at(&Variation::of_parameters(vec![("r".to_owned(), 5e3)])).0.unwrap();
    let mut slices = Slices { session: other, ..Slices::new("R1 a 0 1\n.tran 1u 1m") };
    slices.go_until(0.5e-3);
    assert!((slices.value("v(a)") - 2.5).abs() < 1e-6);
}

#[test]
fn mistakes_are_errors() {
    let mut session = load("V1 a 0 external\nV2 b 0 1\nR1 a b 1k\n.tran 10u 1m");
    for (source, points, problem) in [
        ("v3", &[(0.0, 1.0)][..], "no source `v3`"),
        ("v2", &[(0.0, 1.0)], "no source `v2` with `external`"),
        ("r1", &[], "no source `r1`"),
        ("v1", &[(0.0, f64::NAN)], "not finite"),
        ("v1", &[(f64::INFINITY, 1.0)], "not finite"),
        ("v1", &[(2.0, 1.0), (1.0, 1.0)], "comes after"),
    ] {
        let error = session.drive(source, points).unwrap_err().to_string();
        assert!(error.contains(problem), "{error}");
    }
    for (source, ohms) in [("v1", -1.0), ("v1", f64::NAN), ("v2", 1.0), ("v3", 1.0)] {
        assert!(session.set_resistance(source, ohms).is_err(), "{source} {ohms}");
    }
    let mut slices = Slices { session, ..Slices::new("R1 a 0 1\n.tran 1u 1m") };
    slices.go_until(0.0);
    let waiting = slices.waiting.as_ref().unwrap();
    assert!(slices.session.value(waiting, "v(nowhere)").is_err());
    let row = slices.session.last_row(waiting);
    assert_eq!(row.len(), slices.session.transient_table().variables.len());
}

/// Without a program there is a warning, and only then.
#[test]
fn a_source_that_nobody_sets_gives_a_warning() {
    let mut session = load("V1 a 0 dc 2 external\nR1 a 0 1k\n.tran 10u 1m");
    let analysis = session.analyses()[0].clone();
    for is_set in [false, true] {
        let (mut sink, mut warnings) = (MemorySink::default(), Heard::default());
        let cancel = CancelToken::default();
        let mut run = Run { sink: &mut sink, observer: &mut warnings, cancel: &cancel };
        session.run(&analysis, &mut run).unwrap();
        let found =
            matches!(&warnings.0[..], [SimWarning::Model { instance, .. }] if instance == "v1");
        assert_eq!(found, !is_set, "{:?}", warnings.0);
        let level = if is_set { 3.0 } else { 2.0 };
        let table = sink.into_tables().remove(0);
        assert!((table.columns[1].last().unwrap() - level).abs() < 1e-9);
        session.drive("v1", &[(0.0, 3.0)]).unwrap();
    }
}

/// A DC value counts more than what a program has set, as with every other waveform.
#[test]
fn a_driven_source_can_be_swept() {
    let mut session = load("V1 a 0 external\nR1 a 0 1k\n.op\n.dc v1 0 3 1");
    session.drive("v1", &[(0.0, 5.0)]).unwrap();
    for (analysis, expected) in
        session.analyses().to_vec().iter().zip([&[5.0][..], &[0.0, 1.0, 2.0, 3.0]])
    {
        let (mut sink, cancel) = (MemorySink::default(), CancelToken::default());
        let mut warnings = Heard::default();
        let mut run = Run { sink: &mut sink, observer: &mut warnings, cancel: &cancel };
        session.run(analysis, &mut run).unwrap();
        let table = sink.into_tables().remove(0);
        let found = Signal::resolve(&table.info, "v(a)").unwrap().values(&table);
        assert_eq!(found.len(), expected.len());
        assert!(found.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-9), "{found:?}");
    }
}

/// The nodes that measure currents are in no row.
#[test]
fn hidden_nodes_are_not_read() {
    let mut slices =
        Slices::new("V1 a 0 external\nR1 a b 1k\nR2 b 0 1k\n.probe i(r1)\n.tran 10u 1m");
    slices.session.drive("v1", &[(0.0, 4.0)]).unwrap();
    slices.go_until(0.5e-3);
    let waiting = slices.waiting.as_ref().unwrap();
    let table = slices.session.transient_table();
    let row = slices.session.last_row(waiting);
    assert_eq!(row.len(), table.variables.len());
    for name in ["v(a)", "v(b)", "i(v1)"] {
        assert_eq!(Some(&slices.value(name)), slices.column(name).last(), "{name}");
    }
    assert!((slices.value("v(a,b)") - 2.0).abs() < 1e-6);
}

/// In another process the program sets the present value and what follows.
#[test]
fn a_snapshot_goes_on_with_a_driven_source() {
    let body = "V1 a 0 external\nR1 a b 1k\nC1 b 0 1u\n.tran 10u 10m";
    let mut slices = Slices::new(body);
    slices.session.drive("v1", &[(0.0, 1.0), (1e-3, 1.0), (1.1e-3, 5.0)]).unwrap();
    slices.go_until(2e-3);
    let mut bytes = Vec::new();
    let circuit = &slices.session.deck().circuit;
    slices.waiting.as_mut().unwrap().write(circuit, &mut bytes).unwrap();
    let mut other = Slices::new(body);
    let read = |session: &Session| {
        let analysis = &session.analyses()[0];
        PausedTransient::read(&session.deck().circuit, analysis, &mut &bytes[..])
    };
    assert!(read(&other.session).is_err());
    other.session.drive("v1", &[(0.0, 5.0)]).unwrap();
    other.waiting = Some(read(&other.session).unwrap());
    for slices in [&mut slices, &mut other] {
        slices.session.drive("v1", &[(3e-3, 5.0), (3.1e-3, 0.0)]).unwrap();
        slices.go_until(4e-3);
    }
    assert_eq!(slices.value("v(b)").to_bits(), other.value("v(b)").to_bits());
}
