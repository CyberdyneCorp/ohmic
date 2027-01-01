//! Events and waveforms in Verilog-A models: their times and areas follow by hand, or from
//! the same circuit with built-in devices.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::collections::BTreeMap;
use std::f64::consts::TAU;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::{CancelToken, SimResult};
use ohmic_results::{MemorySink, ResultSink, Run, Silent, Table, TableInfo};
use ohmic_session::{
    AnalysisOutcome, BatchSettings, LoadContext, Loaded, NetlistFiles, PointOutcome, Session,
};

const MODELS: &str = include_str!("verilog/events.va");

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

/// The code and message of every diagnostic.
fn problems(own: &str) -> Vec<String> {
    let loaded = load(own, "V1 a 0 1\nN1 a b own\nR1 b 0 1k\n.op").1;
    let show = |found: &ohmic_base::Diagnostic| format!("{} {}", found.code, found.message);
    loaded.diagnostics.iter().map(show).collect()
}

/// Reads a netlist without title and end, which has the models of this file and `own`.
fn load(own: &str, netlist: &str) -> (Option<Session>, Loaded) {
    let files = [("events.va", MODELS), ("own.va", own)];
    let files = files.map(|(name, text)| (PathBuf::from(name), text.to_owned()));
    let context = LoadContext { files: Arc::new(Memory(files.into())), ..LoadContext::default() };
    let own = if own.is_empty() { "" } else { ".hdl own.va\n.model own m\n" };
    let text = format!("test\n.hdl events.va\n{own}{netlist}\n.end\n");
    Session::parse_in("deck.cir".into(), text, &[], context)
}

fn run(own: &str, netlist: &str) -> Vec<PointOutcome> {
    let (session, loaded) = load(own, netlist);
    let session = session.unwrap_or_else(|| panic!("{netlist}\n{:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    session.run_all(&BatchSettings::new(&cancel)).unwrap()
}

/// Runs the only analysis of a netlist that has one point.
fn outcome(own: &str, netlist: &str) -> AnalysisOutcome {
    let mut point = run(own, netlist).remove(0);
    assert!(point.error.is_none(), "{:?}", point.error);
    point.analyses.remove(0)
}

fn table(own: &str, netlist: &str) -> Table {
    let mut outcome = outcome(own, netlist);
    assert!(outcome.error.is_none(), "{netlist}: {:?}", outcome.error);
    outcome.tables.remove(0)
}

/// The message with which an analysis fails.
fn failure(own: &str, netlist: &str) -> String {
    outcome(own, netlist).error.unwrap_or_else(|| panic!("{netlist} works")).to_string()
}

/// A module `m` with the terminals `a` and `b`.
fn module(declarations: &str, body: &str) -> String {
    format!(
        "`include \"disciplines.vams\"\nmodule m(a, b);\ninout a, b;\nelectrical a, b;\n\
         {declarations}\nanalog begin\n{body}\nend\nendmodule\n"
    )
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let names = || table.info.variables.iter().map(|variable| variable.name.as_str());
    let at = names().position(|known| known == name);
    let at = at.unwrap_or_else(|| panic!("no {name} in {:?}", names().collect::<Vec<_>>()));
    &table.columns[at]
}

fn last(table: &Table, name: &str) -> f64 {
    *column(table, name).last().unwrap()
}

/// The value of a waveform at a time, on straight lines.
fn at(table: &Table, name: &str, time: f64) -> f64 {
    let (times, values) = (&table.columns[0], column(table, name));
    let after = times.partition_point(|known| *known < time).clamp(1, times.len() - 1);
    let (x0, x1) = (times[after - 1], times[after]);
    values[after - 1] + (values[after] - values[after - 1]) * (time - x0) / (x1 - x0)
}

/// The area under a waveform between two times.
fn area(table: &Table, name: &str, from: f64, to: f64) -> f64 {
    let inner = table.columns[0].iter().copied().filter(|time| *time > from && *time < to);
    let times: Vec<f64> = [from].into_iter().chain(inner).chain([to]).collect();
    let part = |pair: &[f64]| {
        let ends = at(table, name, pair[0]) + at(table, name, pair[1]);
        0.5 * ends * (pair[1] - pair[0])
    };
    times.windows(2).map(part).sum()
}

/// When a waveform passes a level upwards, or downwards for a `sign` of -1.
fn passes(table: &Table, name: &str, level: f64, sign: f64) -> Vec<f64> {
    let (times, values) = (&table.columns[0], column(table, name));
    let mut found = Vec::new();
    for index in 1..values.len() {
        let [a, b] = [index - 1, index].map(|at| sign * (values[at] - level));
        if a < 0.0 && b >= 0.0 {
            found.push(times[index - 1] - a / (b - a) * (times[index] - times[index - 1]));
        }
    }
    found
}

#[track_caller]
fn assert_near(found: f64, expected: f64, tolerance: f64) {
    assert!((found - expected).abs() <= tolerance, "{found:e} is not {expected:e}");
}

#[track_caller]
fn assert_all(found: &[f64], expected: &[f64], tolerance: f64) {
    assert_eq!(found.len(), expected.len(), "{found:?} {expected:?}");
    found.iter().zip(expected).for_each(|(a, b)| assert_near(*a, *b, tolerance));
}

#[test]
fn a_crossing_is_found_on_time_in_its_direction() {
    // The sine passes 0.5 at 1/12 and 5/12 of each period of 1 ms.
    let find = |arguments: &str| {
        let body = format!(
            "@(cross(V(a) - 0.5{arguments})) begin seen = $abstime; n = n + 1; end\nV(b) <+ seen;"
        );
        let own = module("real seen; integer n;", &body);
        let table = table(&own, "V1 a 0 sin(0 1 1k)\nN1 a b own\n.tran 20u 1.9m 0 20u");
        let mut seen = column(&table, "v(b)").to_vec();
        seen.dedup();
        assert_eq!(seen.remove(0), 0.0);
        seen
    };
    let [up, down] = [1e-3 / 12.0, 5e-3 / 12.0];
    let both = [up, down, 1e-3 + up, 1e-3 + down];
    let check = |found: &[f64], expected: &[f64], tolerance: f64| {
        assert_all(found, expected, tolerance);
        let is_after = |(found, expected): (&f64, &f64)| *found >= expected - 1e-3 * tolerance;
        assert!(found.iter().zip(expected).all(is_after), "{found:?} is too early");
    };
    // Without a tolerance it is a millionth of the longest step.
    check(&find(""), &both, 2e-11);
    check(&find(", 0"), &both, 2e-11);
    check(&find(", 1"), &[both[0], both[2]], 2e-11);
    check(&find(", -1, 1n"), &[both[1], both[3]], 1e-9);
    check(&find(", 0, 1u, 1u"), &both, 1e-6 / (TAU * 1e3 * 0.75_f64.sqrt()));
    assert!(find(", 2").is_empty() && find(", 0, , , 0").is_empty());
    // Enabled only in the second period.
    check(&find(", +1, , , $abstime > 0.5m"), &[both[2]], 2e-11);
}

#[test]
fn a_loose_tolerance_saves_steps() {
    let steps = |tolerance: &str| {
        let body = format!("@(cross(V(a) - 0.5, 0, {tolerance})) n = n + 1;\nV(b) <+ n;");
        let own = module("integer n;", &body);
        let table = table(&own, "V1 a 0 sin(0 1 1k)\nN1 a b own\n.tran 20u 1.9m 0 20u");
        assert_eq!(last(&table, "v(b)"), 4.0);
        table.columns[0].len()
    };
    assert!(steps("20u") < steps("1p"));
}

/// A step that is repeated, and there are many, does not count twice.
#[test]
fn only_points_that_stand_change_what_is_kept() {
    let own = module(
        "integer n, points; real sum;",
        "@(cross(V(a), 0)) begin n = n + 1; sum = sum + n; end\n\
         @(cross(V(a) - 0.9, 0)) n = n + 100;\n\
         V(b) <+ n + 1000 * sum;",
    );
    // The diode and the coil make the step short at times.
    let deck = "V1 in 0 sin(0 1 1k 10u)\nN1 a b own\nR1 in a 100\nL1 a c 1m\nD1 c 0 dm\nR2 a 0 1k\n\
                .model dm d is=1e-14 cjo=1n\nR3 b 0 1\n.tran 50u 3.2m";
    let table = table(&own, deck);
    let crossings =
        passes(&table, "v(a)", 0.0, 1.0).len() + passes(&table, "v(a)", 0.0, -1.0).len();
    let n = last(&table, "v(b)").rem_euclid(1000.0);
    let high = passes(&table, "v(a)", 0.9, 1.0).len() + passes(&table, "v(a)", 0.9, -1.0).len();
    assert!(crossings >= 6, "{crossings}");
    assert_eq!(n, crossings as f64 + 100.0 * high as f64);
}

#[test]
fn a_kept_variable_counts_from_its_initial_value() {
    let own = module(
        "integer n = 5; integer list[0:2]; real x;",
        "@(timer(1u, 1u)) begin n = n + 1; list[n % 3] = n; end\n\
         x = list[0] + list[1] + list[2];\nV(b) <+ x;",
    );
    let table = table(&own, "N1 0 b own\n.tran 0.1u 4.5u");
    let expected = [0.0, 6.0, 13.0, 21.0, 24.0];
    for (index, expected) in expected.iter().enumerate() {
        assert_eq!(at(&table, "v(b)", 1e-6 * (index as f64 + 0.5)), *expected);
    }
    // Or from what `analog initial` gives it.
    let own = module("integer n;", "@(timer(1u, 1u)) n = n + 1;\nV(b) <+ n;");
    let own = own.replace("analog begin", "analog initial n = 5;\nanalog begin");
    assert_eq!(last(&self::table(&own, "N1 0 b own\n.tran 0.1u 3.5u"), "v(b)"), 8.0);
}

#[test]
fn above_acts_at_rest_and_in_a_sweep_but_cross_does_not() {
    let own = module(
        "integer up, down, crossed;",
        "@(above(V(a) - 0.95)) up = up + 1;\n@(above(0.45 - V(a))) down = down + 1;\n\
         @(cross(V(a) - 0.95)) crossed = 1;\nV(b) <+ up + 10 * down + 100 * crossed;",
    );
    let value = |level: f64, analysis: &str| {
        table(&own, &format!("V1 a 0 {level}\nN1 a b own\n{analysis}"))
    };
    assert_eq!(last(&value(2.0, ".op"), "v(b)"), 1.0);
    assert_eq!(last(&value(0.7, ".op"), "v(b)"), 0.0);
    assert_eq!(last(&value(0.0, ".op"), "v(b)"), 10.0);
    assert_eq!(last(&value(2.0, ".tran 1u 10u"), "v(b)"), 1.0);
    let up = value(0.0, ".dc v1 0 2 0.25");
    assert_eq!(column(&up, "v(b)"), [10., 10., 10., 10., 11., 11., 11., 11., 11.]);
    let down = value(0.0, ".dc v1 1.5 0 -0.5");
    assert_eq!(column(&down, "v(b)"), [1., 1., 1., 11.]);
    // Every point of `.step` begins anew.
    let points = run(&own, "V1 a 0 {x}\nN1 a b own\n.op\n.step param x 1 2 0.5\n.param x=1");
    let all = points.iter().map(|point| last(&point.analyses[0].tables[0], "v(b)"));
    assert_eq!(all.collect::<Vec<_>>(), [1.0; 3]);
}

/// One event at rest can cause another.
#[test]
fn events_at_rest_follow_each_other() {
    let own = module(
        "integer first, second;",
        "@(above(first - 0.5)) second = 1;\n@(above(V(a) - 1)) first = 1;\nV(b) <+ second + first;",
    );
    let table = table(&own, "V1 a 0 2\nN1 a b own\n.op");
    assert_eq!(last(&table, "v(b)"), 2.0);
}

#[test]
fn a_timer_fires_exactly_on_time_and_follows_its_arguments() {
    let own = module(
        "real seen, width = 1u; integer n;",
        "@(timer(0.5u, width)) begin\nseen = $abstime; n = n + 1;\nif (n == 3) width = 2u;\nend\n\
         V(b) <+ seen;",
    );
    let table = table(&own, "N1 0 b own\n.tran 0.7u 8u");
    let mut seen = column(&table, "v(b)").to_vec();
    seen.dedup_by(|a, b| (*a - *b).abs() < 1e-17);
    // After the third event, multiples of 2 us count from the start.
    assert_all(&seen, &[0.0, 0.5e-6, 1.5e-6, 2.5e-6, 4.5e-6, 6.5e-6], 1e-17);

    let once = module(
        "integer n;",
        "@(timer(2u)) n = n + 1;\n@(timer(3u, 1u, , V(a) > 0)) n = n + 10;\nV(b) <+ n;",
    );
    let deck = "V1 a 0 pulse(-1 1 4.5u 1n 1n 1.7u)\nN1 a b own\n.tran 0.3u 8u";
    let table = self::table(&once, deck);
    let found = [1.9e-6, 2.5e-6, 3.5e-6, 4.4e-6, 5.5e-6, 6.1e-6, 7.9e-6]
        .map(|time| at(&table, "v(b)", time));
    assert_eq!(found, [0.0, 1.0, 1.0, 1.0, 11.0, 21.0, 21.0]);
}

#[test]
fn many_periods_do_not_drift() {
    // The last of 10000 events lies where the first one and the period say.
    let own = module("real seen;", "@(timer(0, 0.1u)) seen = $abstime;\nV(b) <+ seen;");
    let table = table(&own, "N1 0 b own\n.tran 1u 1.00005m");
    assert_near(last(&table, "v(b)"), 1e-3, 1e-15);
}

#[test]
fn a_transition_has_the_edges_of_a_pulse() {
    let deck = "V1 in 0 pulse(0 1 1u 1p 1p 3u 10u)\nN1 in a st td=0.4u rise=0.5u fall=1u\n\
                .model st steps\nV2 b 0 pulse(0 1 1.4u 0.5u 1u 2.5u 10u)\n\
                R1 a 0 1k\nC1 a c 1n\nR2 c 0 1k\nC2 b d 1n\nR3 d 0 1k\n.tran 0.2u 18u";
    let table = table("", deck);
    for index in 0..180 {
        let time = 0.1e-6 * f64::from(index);
        assert_near(at(&table, "v(a)", time), at(&table, "v(b)", time), 2e-6);
        assert_near(at(&table, "v(c)", time), at(&table, "v(d)", time), 1e-3);
    }
    // Both corners are points.
    for corner in [1.4e-6, 1.9e-6, 4.4e-6, 5.4e-6] {
        assert!(table.columns[0].iter().any(|time| (time - corner).abs() < 1e-11), "{corner}");
    }
    assert_near(area(&table, "v(a)", 0.0, 9e-6), 3.25e-6, 1e-11);
}

#[test]
fn a_transition_that_is_interrupted_keeps_its_steepness() {
    // Up at 1 us for 1 us, but down again from the middle with 1 V in 2 us.
    let deck = "V1 in 0 pwl(0 0 1u 0 1.000001u 1 1.5u 1 1.500001u 0)\n\
                N1 in a st rise=1u fall=2u\n.model st steps\n.tran 0.1u 4u";
    let table = table("", deck);
    let expected = [(1.25e-6, 0.25), (1.5e-6, 0.5), (2.0e-6, 0.25), (2.5e-6, 0.0), (3e-6, 0.0)];
    for (time, value) in expected {
        assert_near(at(&table, "v(a)", time), value, 1e-5);
    }
}

/// Short pulses go through a long delay, all of them.
#[test]
fn a_long_delay_holds_many_edges() {
    let deck = "V1 in 0 pulse(0 1 0 1p 1p 0.05u 0.1u)\nN1 in a st td=1u rise=1n\n\
                .model st steps\n.tran 0.05u 2u 0 0.05u";
    let table = table("", deck);
    let found = passes(&table, "v(a)", 0.5, 1.0);
    let expected: Vec<f64> = (0..10).map(|index| 1.0005e-6 + 0.1e-6 * f64::from(index)).collect();
    assert_all(&found, &expected, 1e-11);
}

#[test]
fn slew_limits_both_directions() {
    let deck = "V1 in 0 pulse(0 1 1u 1n 1n 5u 20u)\nN1 in a sl up=0.5meg down=-0.25meg\n\
                N2 in b sl up=1g down=-1g\nN3 in c sl2\n.model sl slope\n\
                .model sl2 slope up=0.5meg down=-0.5meg\n.tran 0.1u 15u";
    let table = table("", deck);
    for (time, a, c) in [
        (0.9, 0., 0.),
        (2.0, 0.5, 0.5),
        (3.5, 1., 1.),
        (6.0, 1., 1.),
        (8.0, 0.5, 0.0),
        (11., 0., 0.),
    ] {
        assert_near(at(&table, "v(a)", time * 1e-6), a, 1e-3);
        assert_near(at(&table, "v(c)", time * 1e-6), c, 1e-3);
    }
    let error = column(&table, "v(b)").iter().zip(column(&table, "v(in)"));
    assert!(error.map(|(a, b)| (a - b).abs()).fold(0.0, f64::max) < 1e-9);
}

#[test]
fn a_delayed_sine_is_a_sine() {
    let deck = "V1 in 0 sin(0 1 1meg)\nN1 in a la\n.model la late td=0.3u\nR1 a 0 1k\n.tran 10n 5u";
    let table = table("", deck);
    for index in 0..500 {
        let time = 1e-8 * f64::from(index);
        let expected = (TAU * 1e6 * (time - 0.3e-6)).sin() * f64::from(u8::from(time > 0.3e-6));
        assert_near(at(&table, "v(a)", time), expected, 2.5e-3);
    }
}

/// A delay by less than a time step, and none at all.
#[test]
fn a_short_delay_is_right_within_a_step() {
    let deck = "V1 in 0 pwl(0 0 10u 1)\nN1 in a la td=1n\nN2 in b la td=0\n.model la late\n\
                R1 a 0 1k\n.tran 1u 10u";
    let table = table("", deck);
    assert_near(at(&table, "v(a)", 5e-6), 0.4999, 1e-9);
    assert_near(at(&table, "v(b)", 5e-6), 0.5, 1e-9);
}

/// The same pulse a second time: corners arrive as corners.
#[test]
fn a_delay_is_that_of_a_transmission_line() {
    let deck = "V1 in 0 pulse(0 1 1u 10n 20n 0.7u)\nR1 x 0 50\nN1 in a la td=0.55u\n\
                .model la late\nE1 y 0 in 0 1\nT1 y 0 x 0 z0=50 td=0.55u\n.tran 0.1u 4u";
    let table = table("", deck);
    for index in 0..400 {
        let time = 1e-8 * f64::from(index);
        assert_near(at(&table, "v(a)", time), at(&table, "v(x)", time), 1e-3);
    }
    assert_near(area(&table, "v(a)", 0.0, 4e-6), 0.715e-6, 1e-10);
}

#[test]
fn a_changing_delay_has_a_limit() {
    // The input is the time in us, and so is the delay in V(b, 0) of `m`.
    let own = module(
        "real td;",
        "td = 1u * V(a);\nV(b) <+ absdelay(1M * $abstime, td, 3u) + 100 * absdelay(1M * $abstime, td);",
    );
    let deck = "V1 a 0 pwl(0 1 2u 1 6u 5 8u 5 8.000001u 0.5)\nN1 a b own\n.tran 0.1u 10u";
    let table = table(&own, deck);
    // The second delay stays at 1 us.
    for (time, delay) in [(0.5, 0.5), (1.5, 1.0), (3.0, 2.0), (3.6, 2.6), (7.0, 3.0), (9.0, 0.5)] {
        let expected: f64 = time - delay + 100.0 * f64::max(time - 1.0, 0.0);
        assert_near(at(&table, "v(b)", time * 1e-6), expected, 3e-3);
    }
}

#[test]
fn last_crossing_is_interpolated() {
    let own = module("", "V(b) <+ last_crossing(V(a) - 0.5, -1);");
    let table = table(&own, "V1 a 0 sin(0 1 1k)\nN1 a b own\n.tran 5u 2m 0 5u");
    assert_eq!(at(&table, "v(b)", 0.4e-3), -1.0);
    assert_near(at(&table, "v(b)", 0.9e-3), 5e-3 / 12.0, 1e-8);
    assert_near(last(&table, "v(b)"), 17e-3 / 12.0, 1e-8);
}

/// The example in section 4.5.10 of the manual. The event reads `latest` before the text
/// sets it, and so gets the crossing before this one.
#[test]
fn an_event_reads_what_the_last_point_has_set() {
    let deck = "V1 a 0 sin(0 1 1 0.25)\nN1 a b own\nR1 b 0 1k\n.tran 0.01 5";
    let meter = "@(cross(V(a), +1)) previous = latest;\nlatest = last_crossing(V(a), +1);\n\
                 V(b) <+ latest - previous;";
    for first in ["", "@(initial_step) latest = 0;", "@(initial_step) previous = 0;"] {
        let own = module("real latest, previous;", &format!("{first}\n{meter}"));
        assert_eq!(problems(&own), [""; 0]);
        assert_near(last(&table(&own, deck), "v(b)"), 1.0, 1e-9);
    }
    // Only an event that is there makes the model remember.
    let own = module(
        "parameter integer k = 0; real x, y;",
        "if (k) @(cross(V(a))) y = x;\nx = V(a);\nV(b) <+ x;",
    );
    assert_eq!(last(&table(&own, "V1 a 0 1\nN1 a b own\n.sens v(b)"), "v1"), 1.0);
}

#[test]
fn small_signals_pass_as_the_manual_says() {
    let own = module(
        "",
        "V(b) <+ absdelay(V(a), 1u) + 2 * transition(V(a), 1u, 1u) + 4 * slew(V(a), 1) \
         + 0 * last_crossing(V(a));",
    );
    let table = table(&own, "V1 a 0 dc 1 ac 1\nN1 a b own\nR1 b 0 1\n.ac lin 5 0.1meg 0.9meg");
    let (frequencies, found) = (&table.columns[0], column(&table, "v(b)"));
    for (index, value) in found.as_chunks::<2>().0.iter().enumerate() {
        let angle = -TAU * 1e-6 * frequencies[2 * index];
        assert_near(value[0], 6.0 + angle.cos(), 1e-9);
        assert_near(value[1], angle.sin(), 1e-9);
    }
}

#[test]
fn a_delay_has_a_gain_and_a_distortion_but_no_poles() {
    let own = module("", "V(b) <+ absdelay(V(a) * V(a), 1u);");
    let deck = |line: &str| format!("V1 a 0 dc 1 distof1 1\nN1 a b own\nR1 b 0 1k\n{line}");
    let gain = table(&own, &deck(".tf v(b) v1"));
    assert_near(last(&gain, "transfer_function"), 2.0, 1e-9);
    // Half the square at twice 125 kHz, a quarter of a period late.
    let second = table(&own, &deck(".disto lin 1 125k 125k"));
    assert_all(column(&second, "v(b)"), &[0.0, -0.5], 1e-9);
    let found = failure(&own, &deck(".pz a 0 b 0 vol pz"));
    assert!(found.contains("n1") && found.contains("a delay"), "{found}");
}

#[test]
fn noise_adds_up_with_its_phase() {
    // At 0.5 MHz the direct and the late noise cancel, at 1 MHz they double.
    let own = module("", "V(b) <+ V(a) + absdelay(V(a), 1u);");
    let deck = "V1 in 0 0 ac 1\nR1 in a 1k\nN1 a b own\n.noise v(b) v1 lin 2 0.5meg 1meg";
    let table = table(&own, deck);
    let found = column(&table, "onoise_spectrum");
    let one = (4.0 * 1.380649e-23 * 300.15 * 1e3_f64).sqrt();
    assert!(found[0] < 1e-3 * one, "{found:?}");
    assert_near(found[1], 2.0 * one, 1e-3 * one);
}

#[test]
fn sensitivities_go_through_waveforms_but_not_through_kept_values() {
    let own =
        module("parameter real k = 2;", "V(b) <+ k * transition(V(a), 1u) + absdelay(V(a), 1u);");
    let table = table(&own, "V1 a 0 3\n.model o2 m k=2\nN1 a b o2 k=2\n.sens v(b)");
    assert_near(last(&table, "n1_k"), 3.0, 1e-6);
    let kept = "V1 in 0 1\n.model c comparator\nN1 in b c\nR1 b 0 1\n.sens v(b)";
    let found = failure("", kept);
    assert!(found.contains("`n1`") && found.contains("keeps values"), "{found}");
}

#[test]
fn harmonic_balance_takes_a_delay_and_nothing_else() {
    let deck = "V1 in 0 sin(0 1 1meg)\nN1 in a la td=0.1u\n.model la late\nR1 a b 1k\nD1 b 0 dm\n\
                .model dm d\n.hb 1meg 5";
    let twin = "V1 in 0 sin(0 1 1meg)\nE1 y 0 in 0 1\nT1 y 0 a 0 z0=50 td=0.1u\nR0 a 0 50\nE2 c 0 a 0 1\n\
                R1 c b 1k\nD1 b 0 dm\n.model dm d\n.hb 1meg 5";
    let [own, line] = [deck, twin].map(|deck| table("", deck));
    let (own, line) = (column(&own, "v(b)"), column(&line, "v(b)"));
    assert!(own.len() >= 10 && own.len() == line.len());
    own.iter().zip(line).for_each(|(a, b)| assert_near(*a, *b, 1e-6));

    let clock = "V1 in 0 sin(0 1 1meg)\nN1 in a c\n.model c comparator\nR1 a 0 1k\n";
    for analysis in [".hb 1meg 5", ".pss 1meg 0 a 64 5"] {
        let found = failure("", &format!("{clock}{analysis}"));
        assert!(found.contains("`n1`") && found.contains("`cross`"), "{found}");
    }
    // Shooting cannot remember, so `.pss` goes over to harmonic balance.
    let shot = table("", &deck.replace(".hb 1meg 5", ".pss 1meg 0 a 24 6"));
    let balanced = outcome("", &deck.replace(".hb 1meg 5", ".hb 1meg 6 24")).tables.remove(1);
    assert_eq!(column(&shot, "v(b)"), column(&balanced, "v(b)"));
    let noise = ".pnoise v(a) lin 1 1k 1k fund=1meg";
    let found = failure("", &format!("{clock}{noise}"));
    assert!(found.contains("`n1`") && found.contains("`cross`"), "{found}");
}

#[test]
fn a_model_that_fires_without_end_is_stopped() {
    // The event moves the value back below zero, by itself.
    let own = module("real x = 1;", "@(cross($abstime - x, +1)) x = $abstime + 1f;\nV(b) <+ x;");
    let found = failure(&own, "N1 0 b own\n.tran 1 10");
    assert!(found.contains("n1") && found.contains("almost no time in between"), "{found}");
    let own = module("integer n;", "@(timer(0, 1f)) n = n + 1;\nV(b) <+ n;");
    let found = failure(&own, "N1 0 b own\n.tran 1 10");
    assert!(found.contains("almost no time in between"), "{found}");
}

/// Like a ring of one inverter: the event changes the voltage that it waits for. A point
/// lies on each crossing and one after it, so the events are not quite at one time.
#[test]
fn a_model_that_fires_by_way_of_a_node_is_stopped() {
    let own = module("integer n;", "@(timer(1u)) n = 1;\n@(cross(V(b) - 0.5)) n = !n;\nV(b) <+ n;");
    let found = failure(&own, "N1 0 b own\nR1 b 0 1k\n.tran 0.1u 20u");
    assert!(found.contains("n1") && found.contains("almost no time in between"), "{found}");
}

/// A jump past zero is a crossing, wherever the event that makes it stands in the text.
#[test]
fn an_event_can_cause_another_one_at_the_same_time() {
    for event in ["cross(n - 2.5, +1)", "above(n - 2.5)", "cross(2.5 - n, -1)"] {
        let count = "@(timer(1u, 1u)) n = n + 1;";
        let react = format!("@({event}) begin hits = hits + 1; when = $abstime; end");
        for body in [format!("{count}\n{react}"), format!("{react}\n{count}")] {
            let body = format!("{body}\nV(b) <+ hits + when;");
            let own = module("integer n, hits; real when;", &body);
            let table = table(&own, "N1 0 b own\nR1 b 0 1k\n.tran 0.1u 5.5u");
            assert_near(last(&table, "v(b)"), 1.0 + 3e-6, 1e-12);
        }
    }
    // What an event has moved back past zero has not crossed it again.
    let own = module("integer n;", "@(cross(V(a) - n - 0.5)) n = n + 1;\nV(b) <+ n;");
    let table = table(&own, "V1 a 0 pwl(0 0 10u 5)\nN1 a b own\nR1 b 0 1k\n.tran 0.1u 10u");
    assert_eq!(last(&table, "v(b)"), 5.0);
}

#[test]
fn an_event_can_start_a_timer_at_once() {
    let cause = "@(cross(V(a) - 0.5, +1)) start = $abstime;";
    let timer = "@(timer(start)) n = n + 1;";
    for body in [format!("{cause}\n{timer}"), format!("{timer}\n{cause}")] {
        let own = module("integer n; real start = 1;", &format!("{body}\nV(b) <+ n;"));
        let deck = "V1 a 0 sin(0 1 100k)\nN1 a b own\nR1 b 0 1k\n.tran 0.1u 26u";
        assert_eq!(last(&table(&own, deck), "v(b)"), 3.0);
    }
}

/// The current into a capacitor after a jump: its charge once, then nothing. Without a
/// corner at the end of the jump it changes its sign from point to point for ever.
#[test]
fn a_jump_charges_a_capacitor_once() {
    let bodies = [
        ("V(b) <+ n;", 1e-6),
        ("V(b) <+ transition(n);", 1e-6),
        ("V(b) <+ transition(n, 0.5u);", 1.5e-6),
        ("V(b) <+ absdelay(n, 0.5u);", 1.5e-6),
    ];
    for (body, time) in bodies {
        let own = module("integer n;", &format!("@(timer(1u)) n = 1;\n{body}"));
        let deck = "N1 0 b own\nVm b c 0\nC1 c 0 1n\n.tran 0.1u 3u\n.save v(b) i(vm)";
        let table = table(&own, deck);
        let (times, currents) = (column(&table, "time"), column(&table, "i(vm)"));
        let points = times.windows(2).zip(currents.windows(2));
        let charge: f64 = points.clone().map(|(t, i)| (t[1] - t[0]) * i[1]).sum();
        assert_near(charge, 1e-9, 1e-15);
        let after = times.iter().zip(currents).filter(|(t, _)| **t > time + 0.02e-6);
        let largest = after.map(|(_, current)| current.abs()).fold(0.0, f64::max);
        assert!(largest < 1e-9, "{body}: {largest}");
    }
}

#[test]
fn a_comparator_switches_with_hysteresis() {
    let deck = "V1 in 0 sin(0 1 1k)\nN1 in out c\n.model c comparator\nR1 out 0 1k\n.tran 10u 3m";
    let table = table("", deck);
    let [up, down] = [1e-3 / 12.0, 7e-3 / 12.0];
    let each = |first: f64| [first, first + 1e-3, first + 2e-3].map(|time| time + 5e-9);
    assert_all(&passes(&table, "v(out)", 0.5, 1.0), &each(up), 2e-11);
    assert_all(&passes(&table, "v(out)", 0.5, -1.0), &each(down), 2e-11);
}

#[test]
fn a_sample_is_held() {
    let deck = "V1 in 0 sin(0.2 1 1k)\nV2 clk 0 pulse(0 1 100u 1n 1n 50u 100u)\n\
                N1 in clk out s\n.model s sampler\nR1 out 0 1k\n.tran 7u 1m";
    let table = table("", deck);
    for index in 0..10 {
        let sampled = 1e-4 * f64::from(index) + if index > 0 { 0.5e-9 } else { 0.0 };
        let expected = 0.2 + (TAU * 1e3 * sampled).sin();
        assert_near(at(&table, "v(out)", sampled + 80e-6), expected, 1e-6);
    }
}

#[test]
fn a_pulse_is_as_wide_as_the_input_says() {
    let deck =
        "V1 in 0 0.3\nN1 in out p\n.model p modulator\nR1 out f 1k\nC1 f 0 1u\n.tran 1u 100u";
    let table = table("", deck);
    // Each pulse has the area of its width. The first one has no rising edge.
    for index in 1..10 {
        let begin = 1e-5 * f64::from(index);
        assert_near(area(&table, "v(out)", begin, begin + 1e-5), 3e-6, 1.2e-10);
    }
}

#[test]
fn an_oscillator_counts_the_area_of_its_input() {
    let deck = "V1 in 0 pwl(0 1 10u 1 10.001u 2)\nN1 in out o\n.model o oscillator\nR1 out 0 1k\n\
                .tran 50n 20u";
    let table = table("", deck);
    let slow = (0..10).map(|index| 0.505e-6 + 1e-6 * f64::from(index));
    // From the input of 1.5 V in the middle of its edge.
    let fast = (0..20).map(|index| 10.25525e-6 + 0.5e-6 * f64::from(index));
    let expected: Vec<f64> = slow.chain(fast).collect();
    assert_all(&passes(&table, "v(out)", 0.5, 1.0), &expected, 2e-10);
}

#[test]
fn a_phase_detector_measures_the_delay() {
    let deck = "V1 a 0 pulse(0 1 1u 1n 1n 4u 10u)\nV2 b 0 pulse(0 1 3u 1n 1n 4u 10u)\n\
                N1 a b x d\nN2 b a y d\n.model d detector\nR1 x 0 1k\nR2 y 0 1k\n.tran 0.3u 40u";
    let table = table("", deck);
    assert_near(area(&table, "v(x)", 0.0, 4e-5), 4.0 * 2e-6, 1e-10);
    assert_near(area(&table, "v(y)", 0.0, 4e-5), -4.0 * 2e-6, 1e-10);
}

#[test]
fn what_would_not_run_at_every_point_is_refused() {
    let cases = [
        ("if (V(a) > 0) @(cross(V(a))) n = 1;", "an event behind a condition"),
        ("if (V(a) > 0) n = transition(1, 1);", "`transition` behind a condition"),
        ("V(b) <+ V(a) > 0 ? slew(V(a), 1) : 0;", "`slew` behind a condition"),
        ("V(b) <+ transition(V(a), -1);", "a time of `transition` is negative"),
        ("V(b) <+ absdelay(V(a), -1);", "the delay of `absdelay` is negative"),
        ("V(b) <+ slew(V(a), -1);", "the first rate of `slew` must be above zero"),
        ("V(b) <+ slew(V(a), 1, 1);", "the second rate of `slew` must be below zero"),
        ("@(cross(V(a), 0, -1)) n = 1;", "a tolerance is negative"),
        ("$discontinuity(-2);", "the degree of `$discontinuity` must be"),
    ];
    for (body, message) in cases {
        let found = problems(&module("integer n;", body));
        assert!(found.len() == 1 && found[0].contains(message), "{body}: {found:?}");
    }
    // Conditions on parameters are decided before.
    let own = module(
        "integer n; parameter integer k = 1;",
        "if (k > 0) @(above(V(a))) n = 1;\nV(b) <+ n;",
    );
    assert!(problems(&own).is_empty());
    // A time that depends on the solution is checked at every point.
    let own = module("", "V(b) <+ transition(V(a), 0, 1 - V(a));");
    let found = failure(&own, "V1 a 0 pwl(0 0 1 2)\nN1 a b own\n.tran 0.1 1");
    assert!(found.contains("n1") && found.contains("is negative"), "{found}");
}

#[test]
fn only_values_that_are_lost_get_a_warning() {
    let lost = |body: &str| problems(&module("real x, y;", body)).len();
    assert_eq!(lost("y = x; x = V(a); V(b) <+ x + y;"), 1);
    assert_eq!(lost("y = x; @(cross(V(a))) x = V(a); V(b) <+ x + y;"), 0);
    // An event anywhere in the model makes it remember the variable.
    assert_eq!(lost("y = x; x = V(a); V(b) <+ x + y; @(timer(1)) x = 0;"), 0);
}

#[test]
fn models_speak_and_end_the_analysis_at_events() {
    let own = module(
        "integer n;",
        "@(cross(V(a), 0)) begin\nn = n + 1; $strobe(\"%m: %d at %.3f ms\", n, 1000 * $abstime);\n\
         if (n == 3) $finish;\nend\nV(b) <+ n;",
    );
    let deck = "V1 a 0 sin(0 1 1k 0.1m)\nN1 a b own\n.tran 20u 10m";
    let outcome = outcome(&own, deck);
    assert!(outcome.error.is_none());
    assert_eq!(outcome.texts.len(), 4, "{:?}", outcome.texts);
    assert_eq!(outcome.texts[0], "n1: 1 at 0.600 ms");
    assert_near(*outcome.tables[0].columns[0].last().unwrap(), 1.6e-3, 1e-9);
}

/// Equal devices are evaluated side by side, which must not show in the order of their texts.
#[test]
fn models_speak_in_the_order_of_the_netlist() {
    for body in ["$strobe(\"%m\");", "@(cross(V(a) - 0.5)) $strobe(\"%m\");"] {
        let own = module("parameter real p = 1;", &format!("V(b) <+ p * V(a);\n{body}"));
        let deck = "V1 a 0 pulse(0 1 1n 1n)\nN1 a b own p=1\nN2 a c own p=2\nN3 a d own p=1\n\
                    N4 a e own p=2\n.tran 1n 3n";
        let texts = outcome(&own, deck).texts;
        assert!(!texts.is_empty(), "{body}");
        for four in texts.chunks(4) {
            assert_eq!(four, ["n1", "n2", "n3", "n4"], "{body}");
        }
    }
}

/// The positions of its numbers have 16 bits.
#[test]
fn a_model_with_too_many_numbers_is_an_error() {
    let body = "s = 0;\nfor (i = 0; i < 33000; i = i + 1) s = s + tanh(V(a) * i);\nV(b) <+ s;";
    let found = problems(&module("integer i; real s;", body));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("calculates with too many values at a time"), "{found:?}");
}

/// The value at the first point of an analysis can be kept.
#[test]
fn an_initial_step_may_read_the_solution() {
    let own = module("real start;", "@(initial_step) start = V(a);\nV(b) <+ start;");
    let deck = "V1 a 0 sin(0.3 1 1k)\nR1 a c 1k\nN1 c b own\n";
    let waves = table(&own, &format!("{deck}.tran 20u 1m"));
    assert!(column(&waves, "v(b)").iter().all(|value| (value - 0.3).abs() < 1e-9));
    let sweep = table(&own, &format!("{deck}.dc v1 1 3 1"));
    assert_eq!(column(&sweep, "v(b)"), [1.0; 3]);
}

const TRIANGLE: &str = "V1 a 0 pwl(0 0 1 1 2 0)\nN1 a b own\n.tran 0.01 2";
const HYSTERESIS: &str = "if (V(a) > 0.7) q = 1; else if (V(a) < 0.3) q = 0;\nV(b) <+ q;";

/// The warnings of a run about variables that do not keep their value.
fn lost_values(own: &str, netlist: &str) -> usize {
    let outcome = outcome(own, netlist);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    let warnings = outcome.warnings.iter().map(ToString::to_string);
    warnings.filter(|text| text.contains("does not keep its value")).count()
}

/// Ordinary statements change it, and no event happens at that time.
#[test]
fn a_variable_of_an_initial_step_keeps_its_value() {
    for (first, before) in [("q = 0;", 0.0), ("q = 1;", 0.0), ("begin q = 0; r = 2; end", 0.0)] {
        let body = format!("@(initial_step) {first}\n{HYSTERESIS}");
        let own = module("integer q; real r;", &body);
        let table = table(&own, TRIANGLE);
        for (time, expected) in [(0.5, before), (0.9, 1.0), (1.5, 1.0), (1.9, 0.0)] {
            assert_eq!(at(&table, "v(b)", time), expected, "{first} at {time}");
        }
        assert_eq!(lost_values(&own, TRIANGLE), 0);
    }
    // One element of an array, and an analysis that has an event of its own.
    let body = "@(initial_step(\"tran\")) begin x[0] = 3; x[1] = 4; end\n\
                if (V(a) > 0.7) x[1] = 5;\nV(b) <+ x[1] + x[0];";
    let found = table(&module("real x[0:1];", body), TRIANGLE);
    assert_eq!([0.5, 1.9].map(|time| at(&found, "v(b)", time)), [7.0, 8.0]);
}

/// A sweep passes the values on, as the manual says in 4.6.2. A second analysis begins anew.
#[test]
fn a_sweep_passes_kept_values_on() {
    let own = module("integer q;", &format!("@(initial_step) q = 0;\n{HYSTERESIS}"));
    for (sweep, expected) in [("0 1 0.5", [0.0, 0.0, 1.0]), ("1 0 -0.5", [1.0, 1.0, 0.0])] {
        let found = table(&own, &format!("V1 a 0 0\nN1 a b own\n.dc v1 {sweep}"));
        assert_eq!(column(&found, "v(b)"), expected, "{sweep}");
    }
}

/// Iterations and steps that are taken back leave no trace: each point counts once.
#[test]
fn a_counter_counts_the_points() {
    let own = module(
        "integer n;",
        "@(initial_step) n = 0;\nn = n + 1;\nV(b) <+ n;\nI(a) <+ 1e-14 * (limexp(V(a) / 0.026) - 1);",
    );
    let deck =
        "V1 in 0 pulse(0 2 0.2 1m 1m 0.3 1)\nR1 in a 1k\nC1 a 0 10u\nN1 a b own\n.tran 0.01 2";
    let found = table(&own, deck);
    let counts = column(&found, "v(b)");
    assert!(counts.windows(2).all(|pair| pair[1] - pair[0] == 1.0), "{counts:?}");
}

/// The model sets `x` anew before it matters, or never reads the old value.
#[test]
fn a_memory_that_no_result_needs_is_left_out() {
    let bodies = [
        "@(initial_step) x = 2;\nx = x * V(a);\nV(b) <+ V(a);",
        "@(initial_step) x = 2;\nx = V(a);\nV(b) <+ x;",
        "if (V(a) > 0.5) x = V(a);\nif (V(a) > 0.5) y = x; else y = 1;\nV(b) <+ y;",
        "if (V(a) > 0.5) x = V(a);\nif (!(V(a) > 0.5)) V(b) <+ 1; else V(b) <+ x;",
    ];
    for body in bodies {
        let own = module("real x, y;", body);
        assert_eq!(problems(&own), [""; 0], "{body}");
        // `.sens` refuses a model that keeps something.
        let deck = "V1 a 0 1\nN1 a b own\nR1 b 0 1k\n.sens v(b)";
        assert_eq!(last(&table(&own, deck), "v1"), 1.0, "{body}");
        assert_eq!(lost_values(&own, TRIANGLE), 0, "{body}");
    }
    let own = module("integer q;", &format!("@(initial_step) q = 0;\n{HYSTERESIS}"));
    let refused = failure(&own, "V1 a 0 1\nN1 a b own\nR1 b 0 1k\n.sens v(b)");
    assert!(refused.contains("n1"), "{refused}");
    let refused = failure(&own, "V1 a 0 sin(0 1 1k)\nN1 a b own\nR1 b 0 1k\n.hb 1k 5");
    assert!(refused.contains("n1"), "{refused}");
}

/// Without any event, a variable begins anew. That must not stay hidden.
#[test]
fn a_value_that_is_not_kept_gives_a_warning() {
    let own = module("integer q;", HYSTERESIS);
    assert_eq!(at(&table(&own, TRIANGLE), "v(b)", 1.5), 0.0);
    assert_eq!(lost_values(&own, TRIANGLE), 1);
    // A read at an event asks for the value, as the text says it for one that comes first.
    let own = module("real x, y;", "if (V(a) > 0.7) x = V(a);\n@(timer(1.5)) y = x;\nV(b) <+ y;");
    assert_near(last(&table(&own, TRIANGLE), "v(b)"), 0.7, 0.02);
}

/// Nothing in the text reads the variable, but the user does.
#[test]
fn a_quantity_of_a_device_shows_no_forgotten_value() {
    let own = |first: &str| {
        let body =
            format!("{first}\nif (V(a) > 0.7) q = 1; else if (V(a) < 0.3) q = 0;\nV(b) <+ V(a);");
        module("(* desc = \"state\" *) integer q;", &body)
    };
    let forgets = own("");
    assert_eq!(lost_values(&forgets, TRIANGLE), 1);
    // Quantities that depend on kept values do not exist.
    let keeps = own("@(initial_step) q = 0;");
    assert_eq!(lost_values(&keeps, TRIANGLE), 0);
    let loaded = load(&keeps, &format!("{TRIANGLE}\n.save @n1[q]")).1;
    assert!(loaded.diagnostics.iter().any(|one| one.code == "W0704"), "{:?}", loaded.diagnostics);
}

/// `uic` begins at the given voltages.
#[test]
fn events_begin_with_given_voltages() {
    let own = module(
        "integer n;",
        "@(above(V(a) - 0.5)) n = n + 1;\n@(timer(0, 1)) n = n + 10;\nV(b) <+ n;",
    );
    let deck = "C1 a 0 1u ic=1\nR1 a 0 1k\nN1 a b own\n.tran 10u 1m uic";
    assert_eq!(last(&table(&own, &format!("{deck}\n.ic v(a)=1")), "v(b)"), 11.0);
    // Without them the capacitor lifts the node from 0 V in the first step.
    assert_eq!(last(&table(&own, deck), "v(b)"), 11.0);
}

#[test]
fn a_discontinuity_is_a_corner() {
    // The step after a corner is a tenth of the one before.
    let shortest = |task: &str| {
        let body = format!("x = V(a) > 0.5; if (x > 0) {task}\nV(b) <+ x;");
        let table =
            table(&module("real x;", &body), "V1 a 0 pwl(0 0 1 1)\nN1 a b own\n.tran 0.01 1");
        let times = &table.columns[0];
        let late = times.windows(2).filter(|pair| pair[0] > 0.3 && pair[1] < 0.9);
        late.map(|pair| pair[1] - pair[0]).fold(f64::INFINITY, f64::min)
    };
    assert!(shortest("$discontinuity(0);") < 0.003);
    assert!(shortest(";") > 0.005);
}

/// The slots of a digital part and of models lie side by side.
#[test]
fn models_that_remember_work_beside_digital_parts_and_lines() {
    let deck = "V1 in 0 pulse(0 1 1u 1n 1n 3u 6u)\nN1 in a la td=0.5u\n.model la late\n\
                A1 [a] [d] ad\nA2 d q inv\nA3 [q] [out] da\n.model ad adc_bridge(in_low=0.5 in_high=0.5)\n\
                .model inv d_inverter(rise_delay=0.1u fall_delay=0.1u)\n\
                .model da dac_bridge(out_low=0 out_high=1)\nR1 out 0 1k\n\
                T1 a 0 far 0 z0=50 td=0.2u\nR2 far 0 50\nN2 out b c\n.model c comparator low=0.4\n\
                .tran 0.1u 10u";
    let table = table("", deck);
    assert_all(&passes(&table, "v(out)", 0.5, -1.0), &[1.6e-6, 7.6e-6], 5e-9);
    assert_all(&passes(&table, "v(out)", 0.5, 1.0), &[4.6e-6], 5e-9);
    assert_all(&passes(&table, "v(b)", 0.5, -1.0), &[1.61e-6, 7.61e-6], 1e-8);
    assert_all(&passes(&table, "v(far)", 0.5, 1.0), &[1.7e-6, 7.7e-6], 2e-9);
}

#[test]
fn currents_into_terminals_see_what_is_kept() {
    #[derive(Default)]
    struct Kept(MemorySink, Vec<(f64, Vec<f64>)>);
    impl ResultSink for Kept {
        fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
            self.0.begin(info)
        }
        fn row(&mut self, row: &[f64]) -> SimResult<()> {
            self.0.row(row)
        }
        fn terminal_currents(&mut self, at: f64, currents: &[f64]) -> SimResult<()> {
            self.1.push((at, currents.to_vec()));
            Ok(())
        }
        fn end(&mut self) -> SimResult<()> {
            self.0.end()
        }
    }
    let own = module(
        "integer n;",
        "@(timer(1u, 1u)) n = n + 1;\nI(a, b) <+ 1m * transition(n, 0.3u, 0.2u);",
    );
    let files = Arc::new(Memory([(PathBuf::from("own.va"), own)].into()));
    let context = LoadContext { files, terminal_currents: true, ..LoadContext::default() };
    let text = "test\n.hdl own.va\n.model own m\nV1 a 0 1\nN1 a 0 own\n.tran 0.1u 5u\n.end\n";
    let (session, _) = Session::parse_in("deck.cir".into(), text.to_owned(), &[], context);
    let mut session = session.unwrap();
    let terminals = &session.deck().circuit.detached.as_ref().unwrap().terminals;
    let into =
        terminals.iter().position(|terminal| terminal.element == "n1" && terminal.index == 0);
    let into = into.unwrap();
    let spec = session.analyses()[0].clone();
    let (mut kept, cancel) = (Kept::default(), CancelToken::default());
    let mut run = Run { sink: &mut kept, observer: &mut Silent, cancel: &cancel };
    session.run(&spec, &mut run).unwrap();
    let Kept(memory, currents) = kept;
    let table = memory.into_tables().remove(0);
    let source = column(&table, "i(v1)");
    assert_eq!(source.len(), currents.len());
    for (source, (_, all)) in source.iter().zip(&currents) {
        assert_near(all[into], -source, 1e-9);
    }
    assert_near(last(&table, "i(v1)"), -4e-3, 1e-9);
}

/// Each point of a sweep begins anew, on any number of threads.
#[test]
fn points_of_a_batch_do_not_share_what_is_kept() {
    let deck = ".param w=0.2\nV1 in 0 {w}\nN1 in out p\n.model p modulator\nR1 out 0 1k\n\
                .step param w list 0.2 0.4 0.6 0.8\n.tran 0.2u 95u";
    let points = run("", deck);
    assert_eq!(points.len(), 4);
    for (point, width) in points.iter().zip([0.2, 0.4, 0.6, 0.8]) {
        let table = &point.analyses[0].tables[0];
        assert_near(area(table, "v(out)", 10e-6, 90e-6), width * 80e-6, 1e-9);
    }
}

/// A second run and a reload begin anew as well.
#[test]
fn a_run_leaves_nothing_behind() {
    let own = module("integer n;", "@(timer(0, 1u)) n = n + 1;\nV(b) <+ n;");
    let session = load(&own, "N1 0 b own\n.tran 0.1u 3.5u").0.unwrap();
    let cancel = CancelToken::default();
    let settings = BatchSettings::new(&cancel);
    let [first, second] = [(); 2].map(|()| session.run_all(&settings).unwrap().remove(0));
    let [first, second] =
        [first, second].map(|mut point| point.analyses.remove(0).tables.remove(0));
    assert_eq!(first.columns, second.columns);
    assert_eq!(last(&first, "v(b)"), 4.0);
}

/// Only a jump has a corner at its end. An event that just begins an edge costs no more
/// points than the corner of a source.
#[test]
fn an_event_behind_a_transition_is_no_jump() {
    let ratio = |body: &str| {
        let own = module("integer n;", &format!("@(timer(1u)) n = 1;\nV(b) <+ {body};"));
        let table = table(&own, "N1 0 b own\nR1 b 0 1k\n.tran 0.1u 3u");
        let times = column(&table, "time");
        let at = times.iter().position(|time| (time - 1e-6).abs() < 1e-15).unwrap();
        (times[at + 2] - times[at + 1]) / (times[at + 1] - times[at])
    };
    assert!(ratio("transition(n, 0, 1u)") > 1.5);
    assert!(ratio("transition(n)") < 1.1 && ratio("n") < 1.1);
}

/// All functions of a circuit share the bound, so that many of them do not take many times
/// the memory.
#[test]
fn too_much_that_waits_stops_the_analysis() {
    let edges = "V(b) <+ transition(n, 1, 0.1n);\n".repeat(100);
    let own = module("integer n;", &format!("@(timer(0, 1n)) n = !n;\n{edges}"));
    let found = failure(&own, "N1 0 b own\n.tran 1u 60u");
    assert!(found.contains("n1") && found.contains("transition"), "{found}");
}

#[test]
fn a_default_transition_time_is_not_silently_ignored() {
    let own = module("", "V(b) <+ transition(V(a) > 0.5);");
    let found = problems(&format!("`default_transition 1n\n{own}"));
    assert!(
        found.len() == 1 && found[0].contains("`default_transition has no effect"),
        "{found:?}"
    );
}

/// How often a model with 100 MHz counts something within 2 us, although the longest step
/// takes a hundred periods.
fn periods(declarations: &str, body: &str) -> f64 {
    let declarations = format!("integer n;\nreal f, phase;\n{declarations}");
    let body = format!("f = 100M;\n{body}\nV(b) <+ n;");
    let deck = "N1 a b own\nR1 a 0 1g\nR2 b 0 1\n.tran 1u 2u 0 1u";
    last(&table(&module(&declarations, &body), deck), "v(b)")
}

/// A step over a whole period would see the same side of zero at both ends.
#[test]
fn a_step_skips_no_period_of_an_oscillator() {
    for wave in [
        "sin(6.283185307179586 * idtmod(f, 0, 1))",
        "cos(idtmod(6.283185307179586 * f, 0, 6.283185307179586))",
        "sin(6.283185307179586 * idt(f, 0))",
        "sin(6.283185307179586 * f * $abstime)",
        "idtmod(f, 0, 1) - 0.5",
    ] {
        let direct = format!("@(cross({wave}, +1)) n = n + 1;");
        let by_node = format!("V(a) <+ {wave};\n@(cross(V(a), +1)) n = n + 1;");
        for body in [direct, by_node] {
            let found = periods("", &body);
            assert!((199.0..=200.0).contains(&found), "{body}: {found}");
        }
    }
    let above = "@(above(sin(6.283185307179586 * idtmod(f, 0, 1)))) n = n + 1;";
    assert_near(periods("", above), 200.0, 1.0);
}

/// The top of the wave is above its level for a 7th to a 22nd of each period, less than between five points.
#[test]
fn the_top_of_an_oscillator_passes_its_level() {
    for level in [0.9, 0.95, 0.99] {
        let wave = format!("sin(6.283185307179586 * idtmod(f, 0, 1)) - {level}");
        let found = periods("", &format!("@(cross({wave}, +1)) n = n + 1;"));
        assert_near(found, 200.0, 1.0);
    }
}

/// `last_crossing` waits for a crossing as an event does, and the last one is less than a period ago.
#[test]
fn last_crossing_follows_an_oscillator() {
    let body = "phase = last_crossing(sin(6.283185307179586 * f * $abstime), +1);\n\
                n = ($abstime - phase) * 1e9;";
    let found = periods("", body);
    assert!((0.0..=10.5).contains(&found), "{found} ns");
}

/// The oscillator and the counter are elements of their own, and know nothing of each other.
#[test]
fn an_integral_that_wraps_around_bounds_the_steps_for_other_elements() {
    let own = "`include \"disciplines.vams\"\nmodule m(a, b);\ninout a, b;\nelectrical a, b;\n\
               analog V(a, b) <+ sin(6.283185307179586 * idtmod(100M, 0, 1));\nendmodule\n\
               module counter(a, b);\ninout a, b;\nelectrical a, b;\ninteger n;\nanalog begin\n\
               @(cross(V(a), +1)) n = n + 1;\nV(b) <+ n;\nend\nendmodule\n";
    let netlist = ".model count counter\nN1 a 0 own\nN2 a b count\nR1 b 0 1\n.tran 1u 2u 0 1u";
    assert_near(last(&table(own, netlist), "v(b)"), 199.5, 0.5);
}

/// The step after the jump was planned for the slow oscillator.
#[test]
fn an_oscillator_that_suddenly_runs_faster_loses_no_period() {
    let body = "@(timer(1u)) fast = 1;\nphase = idtmod(fast ? f : 1, 0, 1);\n\
                @(cross(phase - 0.5, +1)) n = n + 1;";
    assert_near(periods("integer fast;", body), 100.0, 1.0);
}

/// The step was chosen while the wave rested, and the wave begins within it.
#[test]
fn a_wave_that_begins_within_a_step_loses_no_period() {
    let body = "@(cross(sin(6.283185307179586 * f * max($abstime - 0.77u, 0)), -1)) n = n + 1;";
    assert_near(periods("", body), 123.0, 0.5);
}

/// Events that switch each other on: a current charges a capacitor of 1 nF up to 1 V and down to 0.
#[test]
fn a_ring_of_events_keeps_its_period() {
    let body = "@(cross(V(a) - 1, +1)) down = 1;\n@(cross(V(a), -1)) begin down = 0; n = n + 1; end\n\
                I(a) <+ 1n * ddt(V(a)) + (down ? 0.2 : -0.2);\nV(b) <+ n;";
    let deck = "N1 a b own\nR1 a 0 1g\nR2 b 0 1\n.ic v(a)=0.5\n.tran 1u 2u 0 1u uic";
    // Up and down take 5 ns each. Each turn comes a little late, as its step ends behind it.
    assert_near(last(&table(&module("integer n, down;", body), deck), "v(b)"), 200.0, 1.0);
}

/// A phase that needs longer than the analysis for one turn adds no points.
#[test]
fn a_slow_integral_that_wraps_around_costs_no_steps() {
    let points = |integral: &str| {
        let body = format!("V(b) <+ {integral};");
        let deck = "V1 a 0 sin(0 1 1k)\nN1 a b own\nR1 b 0 1\n.tran 10u 2m";
        table(&module("", &body), deck).columns[0].len()
    };
    assert_eq!(points("idtmod(1 + V(a), 0, 1)"), points("idt(1 + V(a), 0)"));
}

/// An infinite rate, or none, does not end the analysis.
#[test]
fn an_angle_without_a_finite_rate_bounds_no_step() {
    let body = "@(cross(sin(sqrt($abstime)) - 2)) n = 1;\nV(b) <+ n + idtmod(0, 0, 1);";
    let table = table(&module("integer n;", body), "V1 a 0 1\nN1 a b own\nR1 b 0 1\n.tran 1m 100m");
    assert!(table.columns[0].len() < 300, "{}", table.columns[0].len());
}

/// Twenty peaks of a sine pass a level for a short time only, between two points.
#[test]
fn a_peak_between_two_points_passes_its_level() {
    for (level, step) in [(0.99, "50u"), (0.99, "100u"), (0.999, "50u")] {
        let count = |direction: &str| {
            let body = format!("@(cross(V(a) - {level}{direction})) n = n + 1;\nV(b) <+ n;");
            let deck = format!("V1 a 0 sin(0 1 1k)\nN1 a b own\nR1 b 0 1\n.tran {step} 20m");
            last(&table(&module("integer n;", &body), &deck), "v(b)")
        };
        assert_eq!([", +1", ", -1", ""].map(count), [20.0, 20.0, 40.0], "{level} {step}");
    }
}
