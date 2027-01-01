//! Specifications: their text, conditions, verdicts, and yields that are known from formulas.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::collections::HashMap;
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_session::verify::{
    Finding, Messages, Report, Selection, Specification, Stop, Verdict, Verification,
    VerifySettings,
};
use ohmic_session::{LoadContext, NetlistFiles};

/// Files in memory.
#[derive(Debug)]
struct Files(HashMap<&'static str, String>);

impl NetlistFiles for Files {
    fn locate(&self, path: &Path) -> std::io::Result<PathBuf> {
        let is_known = path.to_str().is_some_and(|name| self.0.contains_key(name));
        if is_known { Ok(path.to_owned()) } else { Err(Error::from(ErrorKind::NotFound)) }
    }

    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        Ok(self.0[path.to_str().unwrap()].clone().into_bytes())
    }
}

fn load(netlist: &str, text: &str) -> (Option<Verification>, Messages) {
    let specification = Specification::parse("a.spec".into(), format!(".netlist a.cir\n{text}\n"));
    let files = Files(HashMap::from([
        ("a.cir", format!("title\n{netlist}\n.end\n")),
        ("a.lib", ".lib tt\n.param r=1k\n.endl\n.lib ss\n.param r=2k\n.endl\n".to_owned()),
        ("bad.lib", ".lib tt\nR9 a 0 1k\n.endl\n.lib ss\nR9 a 0 oops\n.endl\n".to_owned()),
    ]));
    match specification {
        Ok(specification) => {
            specification.load(LoadContext { files: Arc::new(files), ..LoadContext::default() })
        }
        Err(messages) => (None, messages),
    }
}

fn ready(netlist: &str, text: &str) -> Verification {
    let (verification, messages) = load(netlist, text);
    verification.unwrap_or_else(|| panic!("{:#?}", messages.diagnostics))
}

fn run(netlist: &str, text: &str) -> Report {
    let cancel = CancelToken::default();
    ready(netlist, text).run(VerifySettings::new(&cancel)).unwrap()
}

/// The first message, the text it marks, and its line in the specification without the first.
fn problem(netlist: &str, text: &str) -> (String, String, usize) {
    let (verification, messages) = load(netlist, text);
    assert!(verification.is_none(), "{text}");
    let first = messages.diagnostics.iter().find(|d| d.severity == ohmic_base::Severity::Error);
    let first = first.unwrap();
    let source = &messages.sources[first.span.source.0 as usize];
    let marked = &source.text[first.span.start as usize..first.span.end as usize];
    (first.message.clone(), marked.to_owned(), first.span.line_column(&source.text).0 - 1)
}

const DIVIDER: &str = ".param v=10 r=1k\nV1 in 0 {v}\nR1 in out 1k\nR2 out 0 {r}\n.op\n\
                       .meas op level find v(out)";

#[test]
fn every_combination_of_corners_and_values_is_a_condition() {
    let text = ".corner low r=500\n.corner High r=2k\n.condition v=9:11:1 temper=27,100\n\
                .limit level min=3 max=7.5 unit=V\n.limit level max=6.7 when corner=high v=10,9";
    let verification = ready(DIVIDER, text);
    let labels: Vec<_> =
        verification.conditions().iter().map(|c| c.variation.to_string()).collect();
    assert_eq!(labels.len(), 12);
    assert_eq!(labels[0], "low: v=9, temper=27, r=500");
    assert_eq!(labels[11], "High: v=11, temper=100, r=2e3");
    assert_eq!(verification.requirements()[1].conditions, [6, 7, 9, 10]);
    let cancel = CancelToken::default();
    let report = verification.run(VerifySettings::new(&cancel)).unwrap();
    assert_eq!((report.points, report.failed, report.verdict), (12, 0, Verdict::Pass));
    let worst = report.limits[0].worst().unwrap();
    // 9 V over 1k and 500 ohm.
    assert_eq!((worst.condition, worst.sample), (0, None));
    assert!(worst.finding.margin().unwrap().abs() < 1e-8);
    let worst = report.limits[1].worst().unwrap();
    assert_eq!(worst.condition, 7);
    assert!((worst.finding.margin().unwrap() - (6.7 - 20.0 / 3.0)).abs() < 1e-6);
    assert!(report.overall.is_none());
}

#[test]
fn a_missed_limit_names_its_worst_condition() {
    let report =
        run(DIVIDER, ".condition v=8,10,12\n.limit level target=5 tol=10%\n.limit level max=9");
    assert_eq!(report.verdict, Verdict::Miss);
    assert_eq!(report.limits[0].verdict, Some(Verdict::Miss));
    assert_eq!(report.limits[1].verdict, Some(Verdict::Pass));
    // Both ends are 1 V off, and the first one counts.
    let worst = report.limits[0].worst().unwrap();
    assert_eq!(worst.condition, 0);
    assert!((worst.finding.margin().unwrap() + 0.5).abs() < 1e-6);
}

#[test]
fn limits_find_their_conditions() {
    // Rounding makes 5.6e-17 of the zero in this range.
    let text = ".corner \"Slow-hot one\" r=3k\n.corner other\n.condition v=-0.3:0.3:0.1\n\
                .limit level max=9 when corner=\"slow-hot One\" v=0,0.3";
    assert_eq!(ready(DIVIDER, text).requirements()[0].conditions, [3, 6]);
    // A small value is not the zero beside it.
    let text = ".condition v=0,1n,1\n.limit level max=9 when v=0";
    assert_eq!(ready(DIVIDER, text).requirements()[0].conditions, [0]);
}

#[test]
fn a_specification_adds_measurements_and_uses_the_steps_of_the_netlist() {
    let netlist = format!("{DIVIDER}\n.step param v list 5 10\n.step param r list 1k 3k");
    let text = ".meas op half param='level/2'\n.condition r=1k\n.limit half max=2.6 when v=10,5";
    let report = run(&netlist, text);
    assert_eq!(report.points, 2, "`.condition` takes the place of `.step` for r");
    assert_eq!(report.limits[0].worst().unwrap().condition, 1);
}

#[test]
fn corners_choose_sections_of_libraries() {
    let netlist = ".lib a.lib tt\nV1 a 0 1\nR1 a 0 {r}\n.op\n.meas op i find i(v1)";
    let text = ".corner typical\n.corner slow lib tt=ss\n.limit i min=-0.6m when corner=slow\n\
                .limit i max=-0.9m when corner=typical";
    assert_eq!(run(netlist, text).verdict, Verdict::Pass);
    let wrong = ".corner slow lib typical=ss\n.limit i max=1";
    assert_eq!(problem(netlist, wrong).1, "typical");
    let unknown = problem(netlist, ".corner slow lib tt=fs\n.limit i max=1");
    assert!(unknown.0.contains("has no section `fs`"), "{unknown:?}");
    // A mistake in the library of one corner is found before anything runs.
    let bad = netlist.replace("a.lib", "bad.lib").replace("{r}", "1k");
    assert_eq!(problem(&bad, ".corner slow lib tt=ss\n.limit i max=1").1, "oops");
}

#[test]
fn mistakes_point_at_their_place() {
    let limit = ".limit level max=9";
    for (text, message, marked, line) in [
        (".limit lvel max=9", "the netlist has no measurement `lvel`", "lvel", 1),
        (".limit level max=9k9", "`9k9` is not a number", "9k9", 1),
        (".limit level most=9", "a limit has min, max", "most", 1),
        (".limit level", "a limit needs `min`", "level", 1),
        (".limit level min=2 max=1", "`min` is above `max`", "level", 1),
        (".limit level target=2", "`target` and `tol` need each other", "level", 1),
        (".limit level target=0 tol=5%", "the tolerance must be above zero", "5%", 1),
        (".limits level max=9", "this is no statement", ".limits", 1),
        ("level max=9", "this is no statement", "level", 1),
        (".param v=1", "this is no statement", ".param", 1),
        ("* only a comment", "there is no `.limit`", "", 0),
        (&format!("{limit}\n.condition w=1"), "the netlist has no parameter `w`", "w", 2),
        (&format!("{limit}\n.condition v=1:2"), "a range is written", "1:2", 2),
        (&format!("{limit}\n.corner a v=1\n.corner A v=2"), "there is a corner", "A", 3),
        (&format!("{limit}\n.corner a v=1\n.condition\n+ v=2"), "`v` has values", "v", 2),
        (&format!("{limit} when corner=slow"), "there is no corner `slow`", "slow", 1),
        (&format!("{limit} when v=3\n.condition v=1,2"), "no condition has this value", "3", 1),
        (&format!("{limit} when r=1k"), "no condition gives a value to `r`", "r", 1),
        (&format!("{limit}\n.samples 0"), "expected a whole number", "0", 2),
        (&format!("{limit}\n.samples 10 yield=100%"), "expected a share", "100%", 2),
        (&format!("{limit}\n.samples 10 stop=early"), "only `stop=decided`", "early", 2),
        (&format!("{limit} max=8"), "`max` appears twice", "max", 1),
        (&format!("{limit} when v=1 v=2"), "`v` appears twice", "v", 1),
        (&format!("{limit}\n.samples 10 seed=1 seed=2"), "`seed` appears twice", "seed", 2),
        (&format!("{limit}\n.samples 10 width=100%"), "expected a share", "100%", 2),
        (".limit level max=90%", "a percentage is only for", "90%", 1),
        (&format!("{limit}\n.condition v=1,10%"), "a percentage is only for", "10%", 2),
        (&format!("{limit}\n.netlist b.cir"), "there is a `.netlist` already", ".netlist", 2),
        (
            &format!("{limit}\n.end\n.limit level min=1"),
            "statements after `.end`",
            ".limit level min=1",
            3,
        ),
        (&format!("{limit}\n.meas op x fnd v(out)"), "`fnd` is not a supported", "fnd", 2),
        (
            &format!("{limit}\n.meas tran x\n+ max v(out)\n.limit x max=1"),
            "`x` is not measured",
            "x",
            4,
        ),
    ] {
        let found = problem(DIVIDER, text);
        assert!(found.0.starts_with(message), "{text}: {found:?}");
        assert_eq!((found.1.as_str(), found.2), (marked, line), "{text}: {found:?}");
    }
}

#[test]
fn nothing_without_a_number_passes() {
    // A measurement that finds nothing, and a circuit without a solution.
    let netlist = ".param r=1 v=1\nV1 a 0 {v}\nR1 a 0 {r}\nC1 a 0 1p\n.tran 1u 10u\n\
                   .meas tran late when v(a)=2\n.meas tran top max v(a)";
    let report = run(netlist, ".limit late min=-1\n.limit top min=-1");
    assert_eq!((report.verdict, report.failed), (Verdict::Miss, 0));
    assert_eq!(report.limits[1].verdict, Some(Verdict::Pass));
    let Finding::Nothing(reason) = report.limits[0].worst().unwrap().finding else { panic!() };
    assert!(!reason.is_empty());

    let netlist = ".param r=1\nV1 a 0 1\nV2 b 0 1\nB1 c 0 v=ln(-1-{r}*v(a))\nR1 a c 1\nR2 b 0 {r}\n\
                   .op\n.meas op x find v(b)";
    let (text, cancel) = (".condition r=1,0,2\n.limit x min=-9", CancelToken::default());
    let report = ready(netlist, text).run(VerifySettings::new(&cancel)).unwrap();
    assert_eq!(report.verdict, Verdict::Miss);
    assert!(report.failed > 0 && report.failures[0].reason.len() > 5, "{:?}", report.failures);
}

/// Two resistors of 1 kOhm with a deviation of 1 % each, as parts and as a pair from one batch.
const TOLERANCES: &str = ".param shared=agauss(1k,10,1) equal={shared}\nV1 in 0 10\n\
    R1 in out {agauss(1k,10,1)}\nR2 out 0 {agauss(1k,10,1)}\nR3 in twin {equal}\nR4 twin 0 {equal}\n\
    V2 one 0 1\nR5 one 0 {equal}\n.op\n.meas op level find v(out)\n.meas op pair find v(twin)\n\
    .meas op drawn find i(v2)\n.options seed=3";

/// The chance that a normal number is within so many deviations.
fn within(deviations: f64) -> f64 {
    // The integral by Simpson's rule.
    let steps = 1000;
    let width = deviations / f64::from(steps);
    let density = |x: f64| (-x * x / 2.0).exp() / std::f64::consts::TAU.sqrt();
    let inner = (1..steps).map(|k| {
        let weight = if k % 2 == 1 { 4.0 } else { 2.0 };
        weight * density(f64::from(k) * width)
    });
    2.0 * width / 3.0 * (density(0.0) + density(deviations) + inner.sum::<f64>())
}

#[test]
fn spreads_and_yields_agree_with_their_formulas() {
    // The level is 5 V with a deviation of 2.5 V * sqrt(2) * 1 %.
    let deviation = 0.025 * 2.0_f64.sqrt();
    let limits = format!(
        ".samples 4000\n.limit level min={} max={}\n.limit pair target=5 tol=1u\n\
         .limit drawn min=-1.02m",
        5.0 - 1.5 * deviation,
        5.0 + 1.5 * deviation
    );
    let report = run(TOLERANCES, &limits);
    let statistics = &report.limits[0].tallies[0].1;
    let mean = statistics.mean().unwrap();
    assert!((mean - 5.0).abs() < 4.0 * deviation / 4000_f64.sqrt(), "{mean}");
    let found = statistics.deviation().unwrap();
    assert!((found / deviation - 1.0).abs() < 4.0 / 8000_f64.sqrt(), "{found} {deviation}");
    let share = report.limits[0].share.unwrap();
    let expected = within(1.5);
    assert!((expected - 0.866_385_6).abs() < 1e-6);
    assert!(share.interval.low < expected && expected < share.interval.high, "{share:?}");
    let capability = statistics.capability(&ready(TOLERANCES, &limits).requirements()[0].bounds);
    assert!((capability.unwrap() - 0.5).abs() < 0.03, "{capability:?}");
    // What the two resistors of a batch share cancels.
    assert_eq!(report.limits[1].share.unwrap().good, 4000);
    // The current through one resistor is 1/R, beyond 1.02 mA for 1.96 deviations.
    let expected = 1.0 - (1.0 - within((1.0 - 1.0 / 1.02) / 0.01)) / 2.0;
    let share = report.limits[2].share.unwrap();
    assert!(share.interval.low < expected && expected < share.interval.high, "{share:?}");
    assert_eq!(report.verdict, Verdict::Miss);
}

/// Everything in a report that numbers can tell.
fn digest(report: &Report) -> String {
    format!("{report:?}")
}

#[test]
fn results_do_not_depend_on_threads_and_single_samples_can_be_repeated() {
    let text = ".samples 150 seed=9\n.condition temper=0,50\n.limit level min=4.99 max=5.2\n\
                .limit drawn max=-1m when temper=50";
    let verification = ready(TOLERANCES, text);
    let cancel = CancelToken::default();
    let run = |jobs, selection| {
        let settings = VerifySettings { jobs, selection, ..VerifySettings::new(&cancel) };
        verification.run(settings).unwrap()
    };
    let whole = run(1, Selection::default());
    assert_eq!(whole.points, 300);
    for jobs in [2, 5] {
        assert_eq!(digest(&run(jobs, Selection::default())), digest(&whole));
    }
    let worst = whole.limits[0].worst().unwrap();
    let selection = Selection { condition: Some(worst.condition), sample: worst.sample };
    let alone = run(1, selection);
    assert_eq!((alone.points, alone.verdict), (1, Verdict::Miss));
    assert_eq!(alone.limits[0].worst(), Some(worst));
    assert!(alone.overall.is_none());
    let cold = run(1, Selection { condition: Some(0), sample: None });
    assert_eq!((cold.points, cold.limits[1].verdict), (150, None));
    for (condition, sample) in [(Some(2), None), (None, Some(0)), (None, Some(151))] {
        let selection = Selection { condition, sample };
        let settings = VerifySettings { selection, ..VerifySettings::new(&cancel) };
        assert!(verification.run(settings).is_err());
    }
}

#[test]
fn a_sample_is_good_only_if_it_is_under_every_condition() {
    // The two limits cut off different halves.
    let text = ".samples 400\n.condition temper=0,50\n.limit level min=5 when temper=0\n\
                .limit level max=5 when temper=50";
    let report = run(TOLERANCES, text);
    let good = report.limits.iter().map(|limit| limit.share.unwrap().good).sum::<usize>();
    assert_eq!((good, report.overall.unwrap().good), (400, 0));
}

#[test]
fn a_run_stops_when_the_answer_is_clear() {
    let sampled = |samples: &str, tolerance: f64| {
        run(TOLERANCES, &format!(".samples {samples}\n.limit level target=5 tol={tolerance}"))
    };
    let missed = sampled("5000 yield=99% stop=decided", 0.02);
    let share = missed.overall.unwrap();
    assert_eq!((missed.verdict, share.stop, share.total), (Verdict::Miss, Some(Stop::Missed), 50));
    let reached = sampled("5000 yield=90% stop=decided", 0.2);
    let share = reached.overall.unwrap();
    assert_eq!((reached.verdict, share.stop), (Verdict::Pass, Some(Stop::Reached)));
    assert!(share.total < 200, "{share:?}");
    let narrow = sampled("5000 width=10%", 0.05);
    let share = narrow.overall.unwrap();
    assert_eq!(share.stop, Some(Stop::Narrow));
    assert!(share.interval.width() <= 0.1 && share.total < 2000, "{share:?}");
    let few = sampled("60 yield=99%", 0.2);
    assert_eq!((few.verdict, few.overall.unwrap().good), (Verdict::Undecided, 60));
}

#[test]
fn a_cancelled_run_reports_whole_samples_and_never_passes() {
    let text = ".samples 5000\n.condition temper=0,50\n.limit level min=0";
    let verification = ready(TOLERANCES, text);
    let cancel = CancelToken::default();
    let mut seen = 0;
    let mut watch = |_: &ohmic_session::verify::Point<'_>| {
        seen += 1;
        if seen == 101 {
            cancel.cancel();
        }
        Ok(())
    };
    let settings =
        VerifySettings { jobs: 1, watch: Some(&mut watch), ..VerifySettings::new(&cancel) };
    let report = verification.run(settings).unwrap();
    assert!(report.interrupted);
    assert_eq!(report.verdict, Verdict::Undecided);
    let total = report.overall.unwrap().total;
    assert!((50..100).contains(&total) && report.points == 2 * total, "{total}");
}

/// The tables of `.losses` and `.ratings` have limits like any other measurement.
#[test]
fn losses_and_ratings_have_limits() {
    let netlist = ".param supply=10\nv1 a 0 {supply}\nr1 a 0 50 bv_max=20\n.op\n.losses\n.ratings
.meas losses heat find loss(r1)\n.meas ratings worst find worst";
    let text = ".condition supply=10,15\n.limit heat max=5 unit=W\n.limit worst max=60";
    let report = run(netlist, text);
    assert_eq!(report.limits[0].verdict, Some(Verdict::Pass));
    assert_eq!(report.limits[1].verdict, Some(Verdict::Miss), "75 % at 15 V");
}

#[test]
fn values_from_outside_replace_those_of_the_netlist() {
    let netlist = ".param r=1k v=1\nV1 a 0 {v}\nR1 a b {r}\nR2 b 0 1k\n.op\n.meas op x find v(b)";
    let load = |name: &str, value: f64| {
        let text = ".netlist a.cir\n.condition v=10\n.limit x min=7\n";
        let mut specification = Specification::parse("a.spec".into(), text.into()).unwrap();
        specification.set_parameters(vec![(name.to_owned(), value)]);
        let files = Files(HashMap::from([("a.cir", format!("title\n{netlist}\n.end\n"))]));
        specification.load(LoadContext { files: Arc::new(files), ..LoadContext::default() })
    };
    let cancel = CancelToken::default();
    for (r, verdict) in [(250.0, Verdict::Pass), (1000.0, Verdict::Miss)] {
        let report = load("r", r).0.unwrap().run(VerifySettings::new(&cancel)).unwrap();
        assert_eq!(report.verdict, verdict);
    }
    for (name, message) in [("v", "`v` has another value from outside"), ("w", "no parameter `w`")]
    {
        let (verification, messages) = load(name, 1.0);
        assert!(verification.is_none());
        assert!(messages.diagnostics[0].message.contains(message), "{:?}", messages.diagnostics);
    }
}
