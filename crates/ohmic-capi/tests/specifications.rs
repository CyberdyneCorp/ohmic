//! Specifications, and what comes out for them.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

mod common;

use std::ffi::c_void;
use std::path::Path;
use std::ptr::{null, null_mut};

use common::*;
use ohmic_base::CancelToken;
use ohmic_capi::*;
use ohmic_report::{About, Json, faults, optimize, rank, verify};
use ohmic_session::LoadContext;
use ohmic_session::faults::FaultSettings;
use ohmic_session::optimize::OptimizeSettings;
use ohmic_session::rank::RankSettings;
use ohmic_session::verify::{
    Finding, Messages, Report, Selection, Specification, Verification, VerifySettings,
};

const PASS: i32 = 1;
const MISSED: i32 = 2;

const DIVIDER: &str = "A divider
.param vin=10 top=1k spread=0
V1 in  0   {vin}
R1 in  out {top}
R2 out 0   {agauss(1k, 30*spread, 3)}
.op
.meas op level find v(out)
.meas op current find i(v1)
";

const LIMITS: &str = ".title Divider
.netlist divider.cir
.condition vin=9,11
.corner production spread=1
.limit level min=4.45 max=5.6 unit=V
.limit current min=-5.4m
.samples 50 seed=3
";

const SEARCH: &str = ".title Search
.netlist divider.cir
.variable top min=100 max=10k series=E24
.limit level target=3 tol=3% unit=V
.maximize current
";

const CHANGES: &str = ".title Changes
.netlist divider.cir
.condition vin=9,11
.limit level min=4.4 max=5.6 unit=V
.tolerance r1 tol=5%
.tolerance r2 tol=1% sigma=3
.faults drift=20%
";

/// Writes a specification beside its netlist, and gives its path.
fn file(name: &str, text: &str) -> String {
    // Once, so that no other test reads half of it.
    static NETLIST: std::sync::Once = std::sync::Once::new();
    NETLIST.call_once(|| drop(written("divider.cir", DIVIDER)));
    written(name, text)
}

/// What the library for Rust reads.
struct InRust {
    path: String,
    netlist: std::path::PathBuf,
    found: Messages,
    verification: Verification,
}

impl InRust {
    fn open(path: &str) -> Self {
        let specification = Specification::open(Path::new(path)).unwrap().unwrap();
        let netlist = specification.netlist().to_owned();
        let (verification, found) = specification.load(LoadContext::default());
        Self { path: path.to_owned(), netlist, found, verification: verification.unwrap() }
    }

    /// The document that the program writes with `--json`.
    fn document(&self, results: Json) -> String {
        let specification = Path::new(&self.path);
        let about = About { specification, netlist: &self.netlist, found: &self.found };
        about.document(results).to_string()
    }
}

fn open(path: &str) -> *mut OhmicSpecification {
    let (mut specification, path) = (null_mut(), c_text(path));
    let place = &raw mut specification;
    let status = c!(ohmic_specification_from_file(path.as_ptr(), null(), place, null_mut()));
    assert_eq!(status, OK, "{}", error());
    specification
}

/// Calls one of the functions that find something out.
macro_rules! start {
    ($function:ident, $specification:expr, $options:expr) => {{
        let mut made = null_mut();
        let options = $options;
        let status = c!($function($specification, &raw const options, &raw mut made));
        (status, made)
    }};
}

fn same_number(found: f64, expected: Option<f64>) {
    match expected {
        Some(expected) => assert_eq!(found.to_bits(), expected.to_bits()),
        None => assert!(found.is_nan()),
    }
}

fn same_finding(found: &OhmicFinding, condition: usize, sample: Option<u64>, expected: &Finding) {
    assert_eq!((found.condition, found.sample), (condition + 1, sample.unwrap_or(0)));
    same_number(found.value, expected.value());
    same_number(found.margin, expected.margin());
    assert_eq!(found.reason.is_null(), expected.value().is_some());
}

#[test]
fn a_specification_tells_what_it_asks_for() {
    let path = file("about.spec", LIMITS);
    let specification = open(&path);
    let data = record(ohmic_specification_data_of(specification));
    let known = InRust::open(&path);
    assert_eq!(text(data.title), "Divider");
    assert_eq!(text(data.netlist), known.netlist.to_str().unwrap());
    let conditions = records(data.conditions, data.condition_count);
    assert_eq!(conditions.len(), known.verification.conditions().len());
    for (found, expected) in conditions.iter().zip(known.verification.conditions()) {
        assert_eq!(maybe(found.corner), expected.corner);
        let names = texts(found.names, found.value_count);
        let values = array(found.values, found.value_count);
        let found: Vec<_> = names.into_iter().zip(values.iter().copied()).collect();
        let expected: Vec<_> = expected.variation.values().collect();
        assert!(!found.is_empty());
        assert_eq!(found, expected);
    }
    let limits = records(data.limits, data.limit_count);
    assert_eq!(limits.len(), 2);
    assert_eq!((text(limits[0].measurement), text(limits[0].unit)), ("level".into(), "V".into()));
    assert_eq!((limits[0].line, limits[0].min, limits[0].max), (5, 4.45, 5.6));
    assert!(limits[0].target.is_nan() && limits[1].max.is_nan());
    assert_eq!((data.sample_count, data.variable_count), (50, 0));
    assert!(data.confidence > 0.5 && data.required_yield.is_nan());
    ohmic_specification_free(specification);
}

fn same_limits(found: &OhmicVerificationData, expected: &Report) {
    let limits = records(found.limits, found.limit_count);
    assert_eq!(limits.len(), expected.limits.len());
    for (found, expected) in limits.iter().zip(&expected.limits) {
        let tallies = records(found.tallies, found.tally_count);
        assert_eq!(tallies.len(), expected.tallies.len());
        for (found, (at, expected)) in tallies.iter().zip(&expected.tallies) {
            assert_eq!(found.condition, at + 1);
            assert_eq!((found.points, found.missed), (expected.count, expected.missed));
            same_number(found.mean, expected.mean());
            same_number(found.std_dev, expected.deviation());
            let worst = expected.worst.as_ref().unwrap();
            same_finding(record(found.worst), *at, worst.sample, &worst.finding);
        }
        if let Some(expected) = expected.worst() {
            let found = record(found.worst);
            same_finding(found, expected.condition, expected.sample, &expected.finding);
        }
    }
}

#[test]
fn verify_gives_what_the_library_for_rust_gives() {
    let path = file("verify.spec", LIMITS);
    let known = InRust::open(&path);
    let specification = open(&path);
    for selection in [
        Selection::default(),
        Selection { condition: Some(1), sample: None },
        Selection { condition: Some(1), sample: Some(7) },
    ] {
        let cancel = CancelToken::default();
        let settings = VerifySettings { selection, ..VerifySettings::new(&cancel) };
        let expected = known.verification.run(settings).unwrap();
        let options = OhmicVerifyOptions {
            condition: selection.condition.map_or(0, |at| at + 1),
            sample: selection.sample.unwrap_or(0),
            ..zeroed!(OhmicVerifyOptions)
        };
        let (status, verification) = start!(ohmic_specification_verify, specification, options);
        assert_eq!(status, OK, "{}", error());
        let found = record(ohmic_verification_data_of(verification));
        let json = verify::json(&known.verification, &expected);
        assert_eq!(text(found.json), known.document(json));
        assert_eq!((found.points, found.failed_points), (expected.points, expected.failed));
        assert_eq!(found.interrupted, 0);
        assert!(found.optimum.is_null());
        assert_eq!(found.yield_.is_null(), expected.overall.is_none());
        if let Some(expected) = &expected.overall {
            let found = record(found.yield_);
            assert_eq!((found.good, found.samples), (expected.good, expected.total));
            assert_eq!(found.share.to_bits(), expected.share().to_bits());
            assert_eq!(found.low.to_bits(), expected.interval.low.to_bits());
            assert_eq!(found.high.to_bits(), expected.interval.high.to_bits());
        }
        same_limits(found, &expected);
        ohmic_verification_free(verification);
    }
    // The limit for the current is missed with 11 V.
    let (_, verification) =
        start!(ohmic_specification_verify, specification, zeroed!(OhmicVerifyOptions));
    assert_eq!(record(ohmic_verification_data_of(verification)).verdict, MISSED);
    ohmic_verification_free(verification);
    let options = OhmicVerifyOptions { condition: 9, ..zeroed!(OhmicVerifyOptions) };
    let (status, verification) = start!(ohmic_specification_verify, specification, options);
    assert!(status != OK && verification.is_null(), "{}", error());
    ohmic_specification_free(specification);
}

#[test]
fn optimize_gives_what_the_library_for_rust_gives() {
    let path = file("optimize.spec", SEARCH);
    let known = InRust::open(&path);
    let cancel = CancelToken::default();
    let settings =
        OptimizeSettings { simulations: Some(60), seed: 5, ..OptimizeSettings::new(&cancel) };
    let expected = known.verification.optimize(settings).unwrap();
    let specification = open(&path);
    let options = OhmicOptimizeOptions {
        simulations: 60,
        seed: 5,
        has_seed: 1,
        ..zeroed!(OhmicOptimizeOptions)
    };
    let (status, verification) = start!(ohmic_specification_optimize, specification, options);
    assert_eq!(status, OK, "{}", error());
    let found = record(ohmic_verification_data_of(verification));
    let json = optimize::json(&known.verification, &expected);
    assert_eq!(text(found.json), known.document(json));
    assert_eq!(found.verdict, PASS);
    let optimum = record(found.optimum);
    assert_eq!((optimum.passed, optimum.is_largest), (1, 1));
    assert_eq!((optimum.tried, optimum.simulations), (expected.tried, expected.simulations));
    let variables = records(optimum.variables, optimum.variable_count);
    assert_eq!(variables.len(), 1);
    assert_eq!(variables[0].value.to_bits(), expected.values[0].to_bits());
    assert_eq!((text(variables[0].name), text(variables[0].scale)), ("top".into(), "E24".into()));
    assert_eq!(text(optimum.objective), "current");
    let (condition, value) = expected.objective.unwrap();
    assert_eq!(optimum.objective_condition, condition + 1);
    assert_eq!(optimum.objective_value.to_bits(), value.to_bits());
    // The data of the specification knows no value.
    let asked = record(found.specification);
    assert!(records(asked.variables, asked.variable_count)[0].value.is_nan());
    ohmic_verification_free(verification);
    ohmic_specification_free(specification);
}

#[test]
fn rank_gives_what_the_library_for_rust_gives() {
    let path = file("rank.spec", CHANGES);
    let known = InRust::open(&path);
    let specification = open(&path);
    for all in [false, true] {
        let cancel = CancelToken::default();
        let settings = RankSettings { all, ..RankSettings::new(&cancel) };
        let expected = known.verification.rank(settings).unwrap();
        let options = OhmicRankOptions { all: i32::from(all), ..zeroed!(OhmicRankOptions) };
        let (status, ranking) = start!(ohmic_specification_rank, specification, options);
        assert_eq!(status, OK, "{}", error());
        let found = record(ohmic_ranking_data_of(ranking));
        assert_eq!(text(found.json), known.document(rank::json(&known.verification, &expected)));
        let parts = records(found.parts, found.part_count);
        let names: Vec<_> = parts.iter().map(|part| text(part.name)).collect();
        assert_eq!(names, ["v1", "r1", "r2"]);
        assert_eq!((parts[1].value, parts[1].tolerance, parts[1].origin), (1e3, 50.0, 2));
        let measurements = records(found.measurements, found.measurement_count);
        assert_eq!(measurements.len(), if all { 2 } else { 1 });
        for (found, expected) in measurements.iter().zip(&expected.measurements) {
            assert_eq!(text(found.measurement), expected.measurement);
            assert_eq!(found.limit.is_null(), expected.requirement.is_none());
            let places = records(found.conditions, found.condition_count);
            for (found, expected) in places.iter().zip(&expected.places) {
                assert_eq!(found.condition, expected.condition + 1);
                same_number(found.value, expected.nominal.value());
                same_number(found.lowest, Some(expected.lowest));
                same_number(found.highest, Some(expected.highest));
                let effects = records(found.effects, found.effect_count);
                assert_eq!(effects.len(), expected.effects.len());
                for (found, expected) in effects.iter().zip(&expected.effects) {
                    assert!(std::ptr::eq(found.part, parts[expected.source]));
                    same_number(found.up, expected.up.as_ref().ok().copied());
                    same_number(found.down, expected.down.as_ref().ok().copied());
                    same_number(found.share, Some(expected.share));
                }
            }
        }
        // The worst case is beyond the limit, and R1 moves the level most.
        let first = measurements.iter().find(|one| text(one.measurement) == "level").unwrap();
        assert_eq!(text(record(first.tighten_first).name), "r1");
        ohmic_ranking_free(ranking);
    }
    ohmic_specification_free(specification);
}

#[test]
fn faults_give_what_the_library_for_rust_gives() {
    let path = file("faults.spec", CHANGES);
    let known = InRust::open(&path);
    let cancel = CancelToken::default();
    let expected = known.verification.faults(FaultSettings::new(&cancel)).unwrap();
    let specification = open(&path);
    let (status, report) =
        start!(ohmic_specification_faults, specification, zeroed!(OhmicFaultsOptions));
    assert_eq!(status, OK, "{}", error());
    // The records of the specification stay for as long as the results.
    ohmic_specification_free(specification);
    let found = record(ohmic_fault_report_data_of(report));
    assert_eq!(text(record(found.specification).title), "Changes");
    assert_eq!(text(found.json), known.document(faults::json(&known.verification, &expected)));
    assert_eq!((found.planned, found.simulations), (expected.planned, expected.simulations));
    assert_eq!((found.passed, found.has_ratings), (0, 0));
    assert!(record(found.nominal).part.is_null());
    assert_eq!(record(found.nominal).outcome, 1);
    let faults = records(found.faults, found.fault_count);
    assert_eq!(faults.len(), expected.faults.len());
    for (found, expected) in faults.iter().zip(&expected.faults) {
        assert_eq!(text(found.part), expected.fault.part);
        assert_eq!(text(found.fault), expected.fault.describe());
        same_number(found.beyond, Some(expected.consequence.size()));
        let missed = records(found.missed, found.missed_count);
        assert_eq!(missed.len(), expected.consequence.missed.len());
        for (found, expected) in missed.iter().zip(&expected.consequence.missed) {
            same_finding(record(found.finding), expected.condition, None, &expected.finding);
        }
    }
    assert!(faults.iter().any(|fault| fault.outcome == 2));
    assert_eq!(ohmic_messages_count(ohmic_fault_report_messages(report)), 0);
    ohmic_fault_report_free(report);
}

#[test]
fn a_seed_and_parameters_take_the_place_of_those_in_the_text() {
    file("seed.spec", LIMITS);
    let (text_of, path) = (c_text(LIMITS), c_text(&file("memory.spec", "nothing that is read")));
    let parameters = [OhmicValue { name: c"top".as_ptr(), value: 2e3 }];
    let load = |options: OhmicSpecificationOptions| {
        let mut made = null_mut();
        let (options, place) = (&raw const options, &raw mut made);
        let status =
            c!(ohmic_specification_from_text(text_of.as_ptr(), options, place, null_mut()));
        (status, made)
    };
    let json = |options| {
        let (status, specification) = load(options);
        assert_eq!(status, OK, "{}", error());
        let (status, made) =
            start!(ohmic_specification_verify, specification, zeroed!(OhmicVerifyOptions));
        assert_eq!(status, OK, "{}", error());
        let json = text(record(ohmic_verification_data_of(made)).json);
        ohmic_verification_free(made);
        ohmic_specification_free(specification);
        json
    };
    let plain =
        OhmicSpecificationOptions { path: path.as_ptr(), ..zeroed!(OhmicSpecificationOptions) };
    let same = OhmicSpecificationOptions { seed: 3, has_seed: 1, ..plain };
    let other = OhmicSpecificationOptions { seed: 4, has_seed: 1, ..plain };
    assert_eq!(json(plain), json(same));
    assert_ne!(json(plain), json(other));
    let changed =
        OhmicSpecificationOptions { parameters: parameters.as_ptr(), parameter_count: 1, ..plain };
    assert_ne!(json(plain), json(changed));
}

#[test]
fn mistakes_come_with_their_places() {
    let path = file("mistake.spec", ".title X\n.netlist divider.cir\n.limit level\n");
    let (mut made, mut said) = (null_mut(), null_mut());
    let path = c_text(&path);
    let (place, messages) = (&raw mut made, &raw mut said);
    let status = c!(ohmic_specification_from_file(path.as_ptr(), null(), place, messages));
    assert_eq!((status, made), (NETLIST, null_mut()), "{}", error());
    assert_eq!(ohmic_messages_line(said, 0), 3);
    ohmic_messages_free(said);
    let nowhere = c"/nowhere.spec".as_ptr();
    let status = c!(ohmic_specification_from_file(nowhere, null(), place, null_mut()));
    assert_eq!(status, FILE);
    assert!(error().starts_with("cannot read `/nowhere.spec`"), "{}", error());

    // There is nothing to search for, and no fault to try.
    let specification = open(&file("mistake-limits.spec", LIMITS));
    let options = zeroed!(OhmicOptimizeOptions);
    let (status, made) = start!(ohmic_specification_optimize, specification, options);
    assert!(status != OK && made.is_null(), "{}", error());
    ohmic_specification_free(specification);
}

/// Stops after some hundred of the points below.
unsafe extern "C" fn stop_early(done: f64, user: *mut c_void) -> i32 {
    // SAFETY: the test passes a number that lives longer than the call.
    unsafe { *user.cast::<f64>() = done };
    i32::from(done > 1e-4)
}

#[test]
fn a_stop_leaves_what_was_finished() {
    let many = LIMITS.replace(".samples 50", ".samples 1000000");
    let specification = open(&file("stop.spec", &many));
    let mut done = 0.0;
    // Points are kept in groups, which grow with the threads. A stop in the first one leaves nothing.
    let options = OhmicVerifyOptions {
        jobs: 1,
        progress: Some(stop_early),
        user: (&raw mut done).cast(),
        ..zeroed!(OhmicVerifyOptions)
    };
    let (status, verification) = start!(ohmic_specification_verify, specification, options);
    assert_eq!(status, STOPPED, "{}", error());
    assert!(done > 0.0 && done < 1.0);
    let found = record(ohmic_verification_data_of(verification));
    assert_eq!(found.interrupted, 1);
    assert!(found.points > 0 && found.points < 4_000_000);
    assert!(text(found.json).contains(r#""status":"interrupted""#));
    ohmic_verification_free(verification);

    // Before anything began there is nothing to tell.
    let stop = stop_handle();
    assert_eq!(ohmic_stop_request(stop), OK);
    let options = OhmicVerifyOptions { stop, ..zeroed!(OhmicVerifyOptions) };
    let (status, made) = start!(ohmic_specification_verify, specification, options);
    assert_eq!((status, made), (STOPPED, null_mut()));
    ohmic_stop_free(stop);
    ohmic_specification_free(specification);
}

#[test]
fn messages_are_a_part_and_end_with_their_owner() {
    let specification = open(&file("parts.spec", CHANGES));
    let (_, ranking) = start!(ohmic_specification_rank, specification, zeroed!(OhmicRankOptions));
    let (_, verification) =
        start!(ohmic_specification_verify, specification, zeroed!(OhmicVerifyOptions));
    for said in [ohmic_ranking_messages(ranking), ohmic_verification_messages(verification)] {
        assert_eq!(ohmic_messages_count(said), 0);
        ohmic_messages_free(said.cast_mut());
        assert!(error().contains("and is freed with them"), "{}", error());
    }
    let said = ohmic_ranking_messages(ranking);
    ohmic_ranking_free(ranking);
    assert_eq!(ohmic_messages_count(said), 0);
    assert_eq!(error(), "the list of messages was freed, or never was one");
    assert!(ohmic_ranking_data_of(ranking).is_null());
    assert_eq!(error(), "the ranking was freed, or never was one");
    // A handle of another kind is refused.
    assert!(ohmic_ranking_data_of(verification.cast()).is_null());
    assert!(error().contains("expected a handle of the kind `ranking`"), "{}", error());
    ohmic_verification_free(verification);
    ohmic_specification_free(specification);
}

/// A kit as that of IHP: the compiled model in one place, which is not there, and its source in a
/// folder of its own. A path begins with a variable that cargo sets for tests.
#[test]
fn sources_of_compiled_models_are_found_by_variables() {
    let kit = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("compiled-kit");
    std::fs::create_dir_all(kit.join("verilog-a/part")).unwrap();
    let model = "`include \"disciplines.vams\"\nmodule part(a, b); inout a, b; electrical a, b;\n\
                 analog I(a, b) <+ V(a, b) / 250;\nendmodule\n";
    std::fs::write(kit.join("verilog-a/part/part.va"), model).unwrap();
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let up = "/..".repeat(here.components().count() - 1);
    let compiled = format!("$CARGO_MANIFEST_DIR{up}{}/ngspice/osdi/part.osdi", kit.display());
    let netlist = format!(
        "Kit\n.model mine part\nV1 a 0 5\nN1 a 0 mine\n.op\n.meas op i find i(v1)\n\
         .control\npre_osdi {compiled}\n.endc\n"
    );
    let file = c_text(&written("compiled-kit.cir", &netlist));
    let mut circuit = null_mut();
    let place = &raw mut circuit;
    let status = c!(ohmic_circuit_from_file(file.as_ptr(), null(), place, null_mut()));
    assert_eq!(status, OK, "{}", error());
    ohmic_circuit_free(circuit);

    let limits = ".netlist compiled-kit.cir\n.limit i target=-20m tol=1u unit=A\n";
    let specification = open(&written("compiled-kit.spec", limits));
    let options = zeroed!(OhmicVerifyOptions);
    let (status, made) = start!(ohmic_specification_verify, specification, options);
    assert_eq!(status, OK, "{}", error());
    assert_eq!(record(ohmic_verification_data_of(made)).verdict, PASS);
    ohmic_verification_free(made);
    ohmic_specification_free(specification);
}
