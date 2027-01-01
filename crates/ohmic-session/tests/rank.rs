//! Which part matters most, in circuits whose sensitivities follow from formulas.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::collections::HashMap;
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::{CancelToken, SimError};
use ohmic_session::rank::{Effects, Origin, RankSettings, Ranking, State};
use ohmic_session::verify::{Messages, Specification, Verification, VerifySettings};
use ohmic_session::{BatchObserver, LoadContext, NetlistFiles};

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

/// The errors of a specification.
fn refused(netlist: &str, text: &str) -> String {
    let (verification, messages) = load(netlist, text);
    assert!(verification.is_none(), "{text}");
    messages.diagnostics.iter().map(|found| found.message.as_str()).collect::<Vec<_>>().join("; ")
}

fn rank(verification: &Verification) -> Ranking {
    verification.rank(RankSettings::new(&CancelToken::default())).unwrap()
}

/// The changes of the first measurement at both ends, by the name of the source.
fn change(ranking: &Ranking, effects: &Effects, name: &str) -> [f64; 2] {
    let is_same = |at: usize| ranking.sources[at].name == name;
    let effect = effects.effects.iter().find(|effect| is_same(effect.source));
    let effect = effect.unwrap_or_else(|| panic!("no {name} in {:?}", ranking.sources));
    [effect.up.clone().unwrap(), effect.down.clone().unwrap()]
}

fn close(found: f64, expected: f64, tolerance: f64) {
    let error = (found - expected).abs();
    assert!(error <= tolerance * expected.abs(), "{found} instead of {expected}");
}

const DIVIDER: &str = "V1 in 0 10\nR1 in out 3k\nR2 out 0 1k\n.op\n.meas op level find v(out)";

#[test]
fn a_divider_has_the_changes_of_its_formula() {
    let text = ".tolerance r* tol=2% sigma=3\n.tolerance r2 tol=5%\n.limit level target=2.5 tol=1%";
    let ranking = rank(&ready(DIVIDER, text));
    let effects = &ranking.measurements[0].places[0];
    let level = |v: f64, r1: f64, r2: f64| v * r2 / (r1 + r2);
    for (name, up, down) in [
        ("r1", level(10.0, 3060.0, 1e3), level(10.0, 2940.0, 1e3)),
        ("r2", level(10.0, 3e3, 1050.0), level(10.0, 3e3, 950.0)),
        ("v1", level(10.1, 3e3, 1e3), level(9.9, 3e3, 1e3)),
    ] {
        let [above, below] = change(&ranking, effects, name);
        close(above, up - 2.5, 1e-6);
        close(below, down - 2.5, 1e-6);
    }
    let origins: Vec<_> = ranking.sources.iter().map(|s| (s.name.as_str(), s.origin)).collect();
    let given = Origin::Specification;
    assert_eq!(origins, [("v1", Origin::Assumed), ("r1", given), ("r2", given)]);
    // The sums have what somebody gave.
    let [(r1, r2), (low, high)] = [(0.0375, 0.0938), (effects.lowest, effects.highest)];
    close(high - 2.5, r1 + r2, 0.02);
    close(2.5 - low, r1 + r2, 0.02);
    close(effects.deviation, (r1 / 3.0_f64).hypot(r2 / 3.0_f64.sqrt()), 0.01);
    assert_eq!(ranking.tighten_first(&ranking.measurements[0]).unwrap().name, "r2");
    assert!(ranking.is_good() && !ranking.is_assumed);
    assert_eq!(ranking.simulations, 2 + 6);
}

#[test]
fn without_tolerances_everything_changes_by_one_percent() {
    let ranking = rank(&ready(DIVIDER, ".limit level target=2.5 tol=10%"));
    assert!(ranking.is_assumed);
    let effects = &ranking.measurements[0].places[0];
    close(effects.highest, 2.5 + 0.025 + 2.0 * 0.01875, 1e-3);
    assert!(ranking.tighten_first(&ranking.measurements[0]).is_none());
}

#[test]
fn small_changes_agree_with_sens() {
    let netlist = "V1 in 0 10\nR1 in out 3k\nR2 out 0 2k\nD1 out k dd\nR3 k 0 500\n\
                   .model dd d is=1e-14\n.op\n.sens v(out)\n.meas op level find v(out)";
    let verification = ready(netlist, ".tolerance r* v1 tol=0.01%\n.limit level min=0");
    let ranking = rank(&verification);
    let mut found = Vec::new();
    let cancel = CancelToken::default();
    let settings = ohmic_session::BatchSettings::new(&cancel);
    let point = [ohmic_session::Variation::default()];
    verification
        .session()
        .run_points(&point, &settings, |outcome| {
            found.extend(outcome.analyses.into_iter().filter(|run| run.spec.name() == "sens"));
            Ok(())
        })
        .unwrap();
    let table = &found[0].tables[0];
    for (name, value) in [("r1", 3e3), ("r2", 2e3), ("r3", 500.0), ("v1", 10.0)] {
        let columns = table.info.variables.iter().zip(&table.columns);
        let names =
            [name.to_owned(), format!("v({name})"), format!("{name}:dc"), format!("{name}_dc")];
        let own = columns.clone().find(|(column, _)| names.contains(&column.name));
        let (_, own) = own.unwrap_or_else(|| panic!("{:?}", table.info.variables));
        let [up, down] = change(&ranking, &ranking.measurements[0].places[0], name);
        close((up - down) / 2.0, own[0] * value * 1e-4, 1e-3);
    }
}

#[test]
fn a_filter_is_measured_in_ac_and_transient_analysis() {
    let netlist = "V1 in 0 ac 1 pulse(0 1 0 1n 1n 1 2)\nR1 in out 1k\nC1 out 0 1u\n\
                   .ac dec 200 10 10k\n.tran 1u 5m 0 2u\n\
                   .meas ac corner when vdb(out)=-3.0103\n.meas tran rise when v(out)=0.5";
    let text = ".tolerance r1 c1 tol=2%\n.limit corner min=100\n.limit rise max=1";
    let ranking = rank(&ready(netlist, text));
    let tau = 1e-3;
    for (measured, nominal, sign) in
        [(0, 1.0 / (std::f64::consts::TAU * tau), -1.0), (1, 2.0_f64.ln() * tau, 1.0)]
    {
        let effects = &ranking.measurements[measured].places[0];
        for name in ["r1", "c1"] {
            let [up, down] = change(&ranking, effects, name);
            close((up - down) / 2.0, sign * 0.02 * nominal, 0.02);
        }
    }
}

#[test]
fn random_functions_move_one_at_a_time() {
    let netlist = ".param spread=1\nV1 in 0 10\nR1 in out {3k*(1+aunif(0,1%)*spread)}\n\
                   X1 out 0 load r={gauss(1k,3%,3)+agauss(0,10,2)}\n\
                   .subckt load a b r=1\nR1 a b {r}\n.ends\n\
                   .op\n.meas op level find v(out)";
    let ranking =
        rank(&ready(&netlist.replace("1%", "0.01").replace("3%", "0.03"), ".limit level min=0"));
    let names: Vec<_> = ranking.sources.iter().map(|source| source.name.as_str()).collect();
    assert_eq!(names, ["v1", "r1", "x1[r] (1)", "x1[r] (2)"]);
    let effects = &ranking.measurements[0].places[0];
    let level = |r1: f64, r2: f64| 10.0 * r2 / (r1 + r2) - 2.5;
    close(change(&ranking, effects, "r1")[0], level(3030.0, 1e3), 1e-6);
    close(change(&ranking, effects, "x1[r] (1)")[0], level(3e3, 1030.0), 1e-6);
    close(change(&ranking, effects, "x1[r] (2)")[1], level(3e3, 990.0), 1e-6);
    let spread = [0.01875 / 3.0_f64.sqrt(), 0.05625 / 3.0, 0.01875 / 2.0];
    close(effects.deviation, spread.iter().map(|s| s * s).sum::<f64>().sqrt(), 0.01);
}

#[test]
fn the_spread_is_that_of_many_samples() {
    let netlist = "V1 in 0 {agauss(10,0.1,2)}\nR1 in out {aunif(3k,90)}\nR2 out 0 {gauss(1k,0.03,3)}\n\
                   .op\n.meas op level find v(out)";
    let verification = ready(netlist, ".samples 4000 seed=5\n.limit level target=2.5 tol=10%");
    let effects = &rank(&verification).measurements[0].places[0];
    let report = verification.run(VerifySettings::new(&CancelToken::default())).unwrap();
    let (_, tally) = &report.limits[0].tallies[0];
    close(tally.deviation().unwrap(), effects.deviation, 0.03);
}

#[test]
fn a_result_that_rises_at_both_ends_has_the_spread_of_many_samples() {
    for value in ["agauss(0,0.3,3)", "aunif(0,0.3)"] {
        let netlist = format!(
            "V1 a 0 {{{value}}}\nR1 a 0 1k\nB1 s 0 v='v(a)*v(a)'\nR2 s 0 1k\n.op\n\
             .meas op square find v(s)"
        );
        let verification = ready(&netlist, ".samples 20000 seed=5\n.limit square max=1");
        let ranking = rank(&verification);
        let effects = &ranking.measurements[0].places[0];
        let report = verification.run(VerifySettings::new(&CancelToken::default())).unwrap();
        let (_, tally) = &report.limits[0].tallies[0];
        close(effects.deviation, tally.deviation().unwrap(), 0.03);
        let of_source = effects.effects.iter().find(|effect| effect.counts).unwrap();
        close(of_source.share, 1.0, 1e-9);
    }
}

#[test]
fn a_value_that_is_zero_under_the_first_condition_has_its_tolerance() {
    let netlist = ".param v=5\nV1 in 0 {v}\nR1 in 0 1k\n.op\n.meas op level find v(in)";
    for (name, nominal) in [("v", 5.0), ("v1", 5.0)] {
        let text = format!(".condition v=0,5\n.tolerance {name} tol=10%\n.limit level max=9");
        let ranking = rank(&ready(netlist, &text));
        let source = ranking.sources.iter().find(|source| source.name == name).unwrap();
        assert_eq!((source.nominal, source.reach), (nominal, 0.5));
        close(change(&ranking, &ranking.measurements[0].places[1], name)[0], 0.5, 1e-9);
    }
}

#[test]
fn a_waveform_has_no_tolerance() {
    // A share of the DC value would do nothing in .tran, which looks as if V1 did not matter.
    let netlist = "V1 in 0 dc 1 sin(0 1 1k)\nR1 in out 1k\nR2 out 0 1k\n.tran 1u 1m\n\
                   .meas tran peak max v(out)";
    let ranking = rank(&ready(netlist, ".limit peak max=1"));
    assert_eq!(ranking.unchanged, ["v1"]);
    let found = refused(netlist, ".tolerance v1 tol=5%\n.limit peak max=1");
    assert!(found.contains("no value that a tolerance could change"), "{found}");
}

#[test]
fn a_name_with_a_dot_is_no_part_of_a_subcircuit() {
    let netlist = DIVIDER.replace("R1", "R.a");
    let ranking = rank(&ready(&netlist, ".limit level min=0"));
    let names: Vec<_> = ranking.sources.iter().map(|source| source.name.as_str()).collect();
    assert_eq!(names, ["v1", "r.a", "r2"]);
}

#[test]
fn a_tolerance_of_the_specification_replaces_that_of_the_netlist() {
    let netlist = ".param r=1k\nV1 in 0 10\nR1 in out {aunif(3k,300)}\nR2 out 0 {r}\n.op\n\
                   .meas op level find v(out)";
    let text = ".tolerance r1 r tol=1%\n.limit level min=0";
    let ranking = rank(&ready(netlist, text));
    let found: Vec<_> = ranking.sources.iter().map(|s| (s.name.as_str(), s.reach)).collect();
    // The element with the value of a parameter has no tolerance of its own.
    assert_eq!(found, [("r", 10.0), ("v1", 0.1), ("r1", 30.0), ("r2", 10.0)]);
    let effects = &ranking.measurements[0].places[0];
    close(change(&ranking, effects, "r")[0], change(&ranking, effects, "r2")[0], 1e-9);
}

#[test]
fn a_step_of_the_same_element_does_not_hide_its_tolerance() {
    let netlist = format!("{DIVIDER}\n.step r1 list 1k 9k");
    let ranking = rank(&ready(&netlist, ".tolerance r1 tol=1%\n.limit level min=0"));
    let places = &ranking.measurements[0].places;
    for (place, r1) in places.iter().zip([1e3, 9e3]) {
        let level = |r1: f64| 1e4 / (r1 + 1e3);
        close(change(&ranking, place, "r1")[0], level(1.01 * r1) - level(r1), 1e-4);
    }
}

#[test]
fn curved_missing_and_lost_results_are_said_to_be_so() {
    let netlist = "V1 a 0 1\nR1 a 0 1k\nV2 b 0 1\nR2 b 0 1k\nR3 b 0 1k\nB1 s 0 v='(v(a)-1)*(v(a)-1)'\n.op\n\
                   .meas op square find v(s)\n\
                   .meas op level find v(a)";
    let ranking = rank(&ready(netlist, ".limit square max=1\n.limit level min=0"));
    let of = |measured: usize, name: &str| {
        let effects = &ranking.measurements[measured].places[0].effects;
        effects.iter().find(|e| ranking.sources[e.source].name == name).unwrap().state
    };
    assert_eq!(
        [of(0, "v1"), of(1, "v1"), of(1, "r3")],
        [State::Curved, State::Linear, State::None]
    );

    let netlist = "V1 in 0 pulse(0 1 0 1u 1u 1 2)\nR1 in out 1k\nR2 out 0 1k\nC1 out 0 1n\nR3 in 0 1k\n\
                   R4 out 0 1e13\n.tran 1u 20u\n.meas tran late when v(out)=0.4985\n\
                   .meas tran mid when v(out)=0.25";
    let ranking = rank(&ready(netlist, ".limit late max=1\n.limit mid max=1"));
    let state = |measured: usize, name: &str| {
        let effects = &ranking.measurements[measured].places[0];
        let effect = effects.effects.iter().find(|e| ranking.sources[e.source].name == name);
        (effect.unwrap().state, effects.is_incomplete)
    };
    assert_eq!(state(0, "r1"), (State::Missing, true));
    assert_eq!(state(1, "r1").0, State::Linear);
    assert!(matches!(state(1, "r4").0, State::Lost | State::None));
}

#[test]
fn every_measurement_is_ranked_on_request_and_any_number_of_threads_agrees() {
    let netlist = format!("{DIVIDER}\n.meas op current find i(v1)");
    let verification = ready(&netlist, ".limit level min=0");
    let cancel = CancelToken::default();
    let run = |jobs| {
        let settings = RankSettings { jobs, all: true, ..RankSettings::new(&cancel) };
        verification.rank(settings).unwrap()
    };
    let [one, many] = [run(1), run(4)];
    assert_eq!(one.measurements.len(), 2);
    assert_eq!(one.measurements[1].measurement, "current");
    assert_eq!(format!("{one:?}"), format!("{many:?}"));
}

/// Cancels after so many points.
struct Stop(CancelToken, usize);

impl BatchObserver for Stop {
    fn finished(&self, done: usize, _total: usize) {
        if done == self.1 {
            self.0.cancel();
        }
    }
}

#[test]
fn what_was_finished_before_cancelling_counts() {
    let verification = ready(DIVIDER, ".limit level min=0");
    let run = |after| {
        let cancel = CancelToken::default();
        let observer = Stop(cancel.clone(), after);
        let settings = RankSettings { jobs: 1, observer: &observer, ..RankSettings::new(&cancel) };
        verification.rank(settings)
    };
    let ranking = run(7).unwrap();
    assert!(ranking.interrupted && ranking.sources.len() == 2);
    assert_eq!(ranking.measurements[0].places[0].effects.len(), 2);
    assert!(matches!(run(1), Err(SimError::Cancelled)));
}

#[test]
fn mistakes_are_found() {
    for (text, message) in [
        (".tolerance tol=1%", "names of parts are missing"),
        (".tolerance r1", "needs `tol`"),
        (".tolerance r1 tol=5", "between 0 and 100 %"),
        (".tolerance r1 tol=1% sigma=0", "above zero"),
        (".tolerance r1 tol=1% by=2", "has `tol` and perhaps `sigma`"),
        (".tolerance r9 tol=1%", "no element or parameter `r9`"),
        (".tolerance q* tol=1%", "no element or parameter `q*`"),
        (".tolerance d1 tol=1%", "no value that a tolerance could change"),
        (".tolerance zero tol=1%", "is zero"),
    ] {
        let netlist = format!(".param zero=0\n{DIVIDER}\nD1 out 0 dd\n.model dd d");
        let found = refused(&netlist, &format!("{text}\n.limit level min=0"));
        assert!(found.contains(message), "{text}: {found}");
    }
    let without = ready(DIVIDER, ".tolerance r1 tol=1%");
    assert!(without.check_rank(false).unwrap_err().to_string().contains("no `.limit`"));
    assert_eq!(without.check_rank(true).unwrap(), 2 + 6);
}
