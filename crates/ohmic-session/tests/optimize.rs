//! The search for values in circuits whose best values follow from formulas.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::collections::HashMap;
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::{CancelToken, Severity};
use ohmic_session::optimize::{Ending, OptimizeSettings, Optimum};
use ohmic_session::verify::{Finding, Messages, Specification, Verdict, Verification};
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
    let files = Files(HashMap::from([("a.cir", format!("title\n{netlist}\n.end\n"))]));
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

fn optimize(verification: &Verification, simulations: Option<usize>, seed: u64) -> Optimum {
    let cancel = CancelToken::default();
    let settings = OptimizeSettings { simulations, seed, ..OptimizeSettings::new(&cancel) };
    verification.optimize(settings).unwrap()
}

/// The worst value of a limit.
fn worst(optimum: &Optimum, limit: usize) -> f64 {
    optimum.report.limits[limit].worst().unwrap().finding.value().unwrap()
}

const DIVIDER: &str = ".param v=10 r1=1k r2=1k\nV1 in 0 {v}\nR1 in out {r1}\nR2 out 0 {r2}\n.op\n\
                       .meas op level find v(out)\n.meas op error param='abs(level-3.21)'";

/// The values of E24 in the decade from 1 kOhm, with the first of the next one.
fn e24() -> Vec<f64> {
    let digits = [
        10, 11, 12, 13, 15, 16, 18, 20, 22, 24, 27, 30, 33, 36, 39, 43, 47, 51, 56, 62, 68, 75, 82,
        91, 100,
    ];
    digits.map(|digits| f64::from(digits) * 100.0).to_vec()
}

#[test]
fn a_divider_is_as_good_as_the_best_of_all_pairs() {
    let text = ".variable r1 min=1k max=10k series=E24\n.variable r2 min=1k max=10k series=E24\n\
                .minimize error unit=V";
    let error = |r1: f64, r2: f64| (10.0 * r2 / (r1 + r2) - 3.21).abs();
    let pairs = e24().into_iter().flat_map(|r1| e24().into_iter().map(move |r2| error(r1, r2)));
    let best = pairs.fold(f64::INFINITY, f64::min);
    let verification = ready(DIVIDER, text);
    let every = optimize(&verification, Some(700), 1);
    assert_eq!((every.ending, every.tried), (Ending::Exhausted, 625));
    assert!((error(every.values[0], every.values[1]) - best).abs() < 1e-12);
    assert!((every.objective.unwrap().1 - best).abs() < 1e-6, "{:?}", every.objective);
    // A part of them comes close.
    let some = optimize(&verification, Some(300), 1);
    assert!(some.values.iter().all(|value| e24().contains(value)), "{:?}", some.values);
    assert!(some.objective.unwrap().1 < best + 0.03, "{:?}", some.objective);
}

/// A filter of second order, whose frequency and damping have formulas.
const FILTER: &str = ".param r=100 l=1m c=1u\nV1 in 0 ac 1\nR1 in a {r}\nL1 a out {l}\nC1 out 0 {c}\n\
    .ac dec 200 10 1meg\n.meas ac f0 when vp(out)=-1.5707963 cross=1\n\
    .meas ac q find vm(out) when vp(out)=-1.5707963 cross=1";

#[test]
fn a_filter_gets_its_frequency_and_damping() {
    let text = ".variable r min=1 max=10k scale=log\n.variable c min=1n max=10u scale=log\n\
                .limit f0 target=5k tol=0.5% unit=Hz\n.limit q target=0.7071 tol=1%";
    let verification = ready(FILTER, text);
    for seed in 1..=3 {
        let found = optimize(&verification, None, seed);
        assert_eq!((found.report.verdict, found.ending), (Verdict::Pass, Ending::Met));
        assert!(found.simulations < 120, "{}", found.simulations);
        // The formulas agree with the values that are reported.
        let (r, c) = (found.values[0], found.values[1]);
        let frequency = 1.0 / (std::f64::consts::TAU * (1e-3 * c).sqrt());
        let quality = (1e-3 / c).sqrt() / r;
        assert!((frequency / 5e3 - 1.0).abs() < 0.006, "{frequency}");
        assert!((quality * std::f64::consts::SQRT_2 - 1.0).abs() < 0.012, "{quality}");
    }
}

#[test]
fn the_worst_condition_counts() {
    // The level is v * r2 / 10k. With 12 V it must stay below 6 V, so r2 is 1k at most.
    let netlist = ".param v=10 r2=1k\nV1 in 0 {v}\nR1 in out {10k-r2}\nR2 out 0 {r2}\n.op\n\
                   .meas op level find v(out)";
    let text = ".condition v=8,10,12\n.variable r2 min=100 max=9k\n.limit level max=6 unit=V\n\
                .maximize level";
    let verification = ready(netlist, text);
    let found = optimize(&verification, None, 1);
    assert_eq!(found.report.verdict, Verdict::Pass);
    assert!((found.values[0] / 5000.0 - 1.0).abs() < 1e-3, "{:?}", found.values);
    // The objective is that at the lowest supply.
    let (condition, value) = found.objective.unwrap();
    assert!(condition == 0 && (value - 4.0).abs() < 4e-3, "{value}");
    assert_eq!(found.simulations, 3 * found.tried);
    // The report is about the values that are given, as `verify` finds them.
    let netlist = netlist.replace("r2=1k", &format!("r2={}", found.values[0]));
    let cancel = CancelToken::default();
    let settings = ohmic_session::verify::VerifySettings::new(&cancel);
    let checked = ready(&netlist, text).run(settings).unwrap();
    assert_eq!(format!("{checked:?}"), format!("{:?}", found.report));
}

#[test]
fn a_limit_that_cannot_hold_is_named() {
    let text = ".variable r1 min=1k max=10k scale=log\n.limit level max=9 unit=V\n\
                .limit level min=9.5 unit=V\n.minimize error";
    let found = optimize(&ready(DIVIDER, text), None, 1);
    assert_eq!(found.report.verdict, Verdict::Miss);
    let verdicts: Vec<_> = found.report.limits.iter().map(|limit| limit.verdict).collect();
    // With r1 = 1k the level is 5 V, the most that there is.
    assert_eq!(verdicts, [Some(Verdict::Pass), Some(Verdict::Miss)]);
    assert!((worst(&found, 1) - 5.0).abs() < 1e-6 && found.values == [1000.0]);
    assert!(found.tried <= 400);
}

#[test]
fn simulations_that_fail_do_not_end_the_search() {
    // Without a solution where r is above 2.
    let netlist = ".param r=2.9\nV1 a 0 1\nV2 b 0 {r}\nB1 c 0 v=ln(2-{r}*v(a))\nR1 a c 1\nR2 b 0 1\n\
                   .op\n.meas op x find v(b)";
    let text = ".variable r min=0.5 max=3\n.limit x min=1.5\n.maximize x";
    let found = optimize(&ready(netlist, text), Some(150), 1);
    assert_eq!(found.report.verdict, Verdict::Pass);
    assert!((1.9..2.0).contains(&found.values[0]), "{:?}", found.values);
    // Nothing else is left if none works.
    let text = ".variable r min=2.5 max=3\n.limit x min=1.5";
    let found = optimize(&ready(netlist, text), Some(60), 1);
    assert_eq!(found.report.verdict, Verdict::Miss);
    let finding = found.report.limits[0].worst().unwrap().finding;
    assert!(matches!(finding, Finding::Nothing(_)), "{finding:?}");
}

#[test]
fn an_objective_without_a_value_is_no_success() {
    let netlist = format!("{DIVIDER}\n.meas op never find v(out) when v(out)=77");
    let text = ".variable r1 min=1k max=2k\n.limit level min=1\n.minimize never";
    let verification = ready(&netlist, text);
    let found = optimize(&verification, Some(40), 1);
    assert_eq!((found.report.verdict, found.objective), (Verdict::Pass, None));
    assert!(!found.is_good(&verification));
}

#[test]
fn elements_have_values_too() {
    let text = ".variable R1 min=100 max=10k scale=log\n.variable v1 min=5 max=20\n\
                .limit level target=8 tol=0.01 unit=V\n.limit i max=2m\n.limit i min=1.9m\n\
                .meas op i param='v(out)/1k'";
    let netlist = "V1 in 0 10\nR1 in out 1k\nR2 out 0 4k\n.op\n.meas op level find v(out)";
    let text = text.replace("'v(out)/1k'", "'level/4k'");
    let found = optimize(&ready(netlist, &text), None, 1);
    let (r1, v1) = (found.values[0], found.values[1]);
    assert!((v1 * 4e3 / (4e3 + r1) - 8.0).abs() < 0.0101, "{v1} {r1}");
    let verification = ready(netlist, &text);
    let label = verification.variation(&[2e3, 12.0]).to_string();
    assert_eq!(label, "r1=2e3, v1=12");
}

#[test]
fn a_seed_gives_the_same_answer_for_any_number_of_threads() {
    let text = ".variable r min=1 max=10k scale=log\n.variable c min=1n max=10u series=E12\n\
                .condition temper=0,60\n.limit f0 min=5k max=6k\n.maximize q";
    let verification = ready(FILTER, text);
    let cancel = CancelToken::default();
    let run = |jobs, seed| {
        let settings = OptimizeSettings {
            jobs,
            seed,
            simulations: Some(150),
            ..OptimizeSettings::new(&cancel)
        };
        format!("{:?}", verification.optimize(settings).unwrap())
    };
    let one = run(1, 7);
    assert_eq!(run(4, 7), one);
    assert_eq!(run(3, 7), one);
    assert_ne!(run(3, 8), one);
}

#[test]
fn the_number_of_simulations_is_limited() {
    let text = ".variable r1 min=1k max=10k\n.condition v=9,10,11\n.minimize error";
    let verification = ready(DIVIDER, text);
    let found = optimize(&verification, Some(20), 1);
    assert_eq!((found.tried, found.simulations, found.ending), (6, 18, Ending::Limit));
    let cancel = CancelToken::default();
    let settings = OptimizeSettings { simulations: Some(2), ..OptimizeSettings::new(&cancel) };
    let error = verification.optimize(settings).unwrap_err().to_string();
    assert!(error.contains("needs 3 simulations"), "{error}");
    cancel.cancel();
    assert!(verification.optimize(OptimizeSettings::new(&cancel)).is_err());
    let nothing = ready(DIVIDER, ".limit level min=1");
    let cancel = CancelToken::default();
    let error = nothing.optimize(OptimizeSettings::new(&cancel)).unwrap_err().to_string();
    assert!(error.contains("no `.variable`"), "{error}");
}

#[test]
fn a_source_with_a_waveform_gets_a_warning() {
    let netlist = "V1 a 0 sin(0 1 1k)\nV2 b 0 1\nR1 a 0 1\nR2 b 0 1\n.tran 10u 1m\n\
                   .meas tran most max v(a)";
    let (verification, messages) =
        load(netlist, ".variable V1 min=1 max=5\n.variable V2 min=1 max=5\n.limit most min=3");
    assert!(verification.is_some());
    let [warning] = &messages.diagnostics[..] else { panic!("{:?}", messages.diagnostics) };
    assert!(warning.message.starts_with("`v1` has a waveform"), "{}", warning.message);
    assert_eq!(warning.span.line_column(&messages.sources[0].text).0, 2);
}

/// The first error, the text it marks, and its line in the specification without the first.
fn problem(text: &str) -> (String, String, usize) {
    let netlist = format!(
        "{DIVIDER}\nL1 out 0 1\nL2 out 0 1\nK1 l1 l2 0.5\nL3 out x 1\nD1 x 0 d\n\
                           .model d d\n.step R2 1k 3k 1k"
    );
    let (verification, messages) = load(&netlist, text);
    assert!(verification.is_none(), "{text}");
    let first = messages.diagnostics.iter().find(|d| d.severity == Severity::Error).unwrap();
    let source = &messages.sources[first.span.source.0 as usize];
    let marked = &source.text[first.span.start as usize..first.span.end as usize];
    (first.message.clone(), marked.to_owned(), first.span.line_column(&source.text).0 - 1)
}

#[test]
fn mistakes_point_at_their_place() {
    for (text, message, marked) in [
        (".variable", "the name of a parameter or an element is missing", ".variable"),
        (".variable r1 min=1", "a variable needs `min` and `max`", "r1"),
        (".variable r1 min=2 max=1", "`min` must be below `max`", "r1"),
        (".variable r1 min=0 max=1 scale=log", "`min` must be above zero", "scale"),
        (".variable r1 min=-1 max=1 series=E24", "`min` must be above zero", "series"),
        (".variable r1 min=1 max=2 scale=cubic", "a scale is `linear` or `log`", "cubic"),
        (".variable r1 min=1 max=2 series=E25", "the series are E3", "E25"),
        (".variable r1 min=11 max=12 series=E3", "this series has no value", "E3"),
        (".variable r1 min=1 max=2 series=E3 scale=log", "a series has a scale", "scale"),
        (".variable r1 min=1 max=2 step=1", "a variable has min, max", "step"),
        (".variable r9 min=1 max=2", "the netlist has no parameter or element `r9`", "r9"),
        (".variable d1 min=1 max=2", "`d1` has no single value", "d1"),
        (".variable l1 min=1 max=2", "`l1` is coupled to another inductor", "l1"),
        (".variable v min=1 max=2\n.condition v=1,2", "`v` has values in the conditions too", "v"),
        (".variable v min=1 max=2\n.variable V min=1 max=2", "there is a `.variable`", "V"),
        (".minimize nothing", "the netlist has no measurement `nothing`", "nothing"),
        (".minimize level\n.maximize level", "only one measurement can be", ".maximize"),
        (".minimize level max=3", "only `unit=`", "max"),
        (".minimize level when v=3", "no condition gives a value", "v"),
    ] {
        let found = problem(&format!("{text}\n.limit level max=9"));
        assert!(found.0.starts_with(message), "{text}: {found:?}");
        assert_eq!(found.1, marked, "{text}: {found:?}");
    }
}

#[test]
fn steps_of_the_netlist_are_conditions_but_not_those_of_a_variable() {
    let netlist = format!("{DIVIDER}\n.step param r1 1k 3k 1k\n.step param v list 5 10");
    let text = ".variable r1 min=1k max=10k\n.limit level max=4";
    assert_eq!(ready(&netlist, text).conditions().len(), 2);
    assert_eq!(ready(&netlist, ".limit level max=4").conditions().len(), 6);
}

/// An amplifier with one transistor, with a gain, a swing and a current that pull at each other.
const AMPLIFIER: &str = ".param rc=1k re=100 rb=100k\nVcc vcc 0 12\nVin in 0 dc 0 ac 1\nC1 in b 10u\n\
    R1 vcc b {rb}\nR2 b 0 {rb/8}\nRc vcc c {rc}\nRe e 0 {re}\nC2 e x 100u\nRx x 0 47\nQ1 c b e n\n\
    .model n npn(is=1e-14 bf=200 vaf=80 cjc=4p tf=0.4n)\n.op\n.ac dec 20 100 100meg\n\
    .meas op level find v(c)\n.meas op current find par('-i(vcc)')\n.meas ac gain find vdb(c) at=10k\n\
    .meas ac band when vdb(c)='gain-3' fall=1";

#[test]
fn an_amplifier_meets_several_goals() {
    let text = ".variable rc min=100 max=100k scale=log\n.variable re min=10 max=10k scale=log\n\
                .variable rb min=5k max=2meg series=E12\n.condition temper=0,70\n\
                .limit gain min=28 unit=dB\n.limit level min=5 max=8 unit=V\n.limit band min=10meg\n\
                .minimize current unit=A";
    let verification = ready(AMPLIFIER, text);
    let costs = [1, 2].map(|seed| {
        let found = optimize(&verification, None, seed);
        assert!(found.is_good(&verification), "{:?}", found.report);
        assert!(found.tried < 800, "{}", found.tried);
        found.objective.unwrap().1
    });
    // Two searches from different places agree.
    assert!((costs[0] / costs[1] - 1.0).abs() < 0.1, "{costs:?}");
    // The limits alone need few simulations.
    let text = text.replace(".minimize current unit=A", "");
    let found = optimize(&ready(AMPLIFIER, &text), None, 1);
    assert!(found.report.verdict == Verdict::Pass && found.tried < 150, "{}", found.tried);
}
