//! Random numbers in analog code: which ones a model gets, and when it gets a new one.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::collections::BTreeMap;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::distribution::whole_between;
use ohmic_base::{CancelToken, Distribution};
use ohmic_results::Table;
use ohmic_session::{
    AnalysisOutcome, BatchSettings, LoadContext, Loaded, NetlistFiles, PointOutcome, Session,
};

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

/// A module `m` with the terminals `a` and `b`.
fn module(declarations: &str, body: &str) -> String {
    format!(
        "`include \"disciplines.vams\"\nmodule m(a, b);\ninout a, b;\nelectrical a, b;\n\
         {declarations}\nanalog begin\n{body}\nend\nendmodule\n"
    )
}

/// Loads a netlist without title and end, which has the module `m` as the model `own`.
fn load(file: &str, own: &str, netlist: &str) -> (Option<Session>, Loaded) {
    let files = BTreeMap::from([(PathBuf::from(file), own.to_owned())]);
    let context = LoadContext { files: Arc::new(Memory(files)), ..LoadContext::default() };
    let text = format!("test\n.hdl {file}\n.model own m\n{netlist}\n.end\n");
    Session::parse_in("deck.cir".into(), text, &[], context)
}

fn problems(own: &str) -> String {
    let loaded = load("own.va", own, "N1 a b own\nR1 a 0 1k\nR2 b 0 1k\n.op").1;
    loaded.diagnostics.iter().map(|one| format!("{} {}\n", one.code, one.message)).collect()
}

fn points(file: &str, own: &str, netlist: &str) -> Vec<PointOutcome> {
    let (session, loaded) = load(file, own, netlist);
    let session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    session.run_all(&BatchSettings::new(&CancelToken::default())).unwrap()
}

fn outcomes(own: &str, netlist: &str) -> Vec<AnalysisOutcome> {
    let mut points = points("own.va", own, netlist);
    assert_eq!(points.len(), 1);
    let point = points.remove(0);
    assert!(point.error.is_none(), "{:?}", point.error);
    point.analyses
}

fn table(own: &str, netlist: &str) -> Table {
    table_of(outcomes(own, netlist).remove(0))
}

fn table_of(mut outcome: AnalysisOutcome) -> Table {
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    outcome.tables.remove(0)
}

fn warnings(outcome: &AnalysisOutcome) -> String {
    outcome.warnings.iter().map(|warning| format!("{warning}\n")).collect()
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let at = table.info.variables.iter().position(|variable| variable.name == name).unwrap();
    &table.columns[at]
}

/// The different values of a waveform, one after the other, each of which holds for some points.
fn levels(table: &Table, name: &str) -> Vec<f64> {
    let mut values = column(table, name).to_vec();
    values.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    values
}

/// So many numbers of a distribution, as [`Distribution::standard`] gives them.
fn standard(kind: Distribution, first: i32, shape: f64, count: usize) -> Vec<f64> {
    let mut seed = first;
    let next = |_| {
        let (value, next) = kind.standard(seed, shape);
        seed = next;
        value
    };
    (0..count).map(next).collect()
}

#[track_caller]
fn assert_all(found: &[f64], expected: &[f64]) {
    assert_eq!(found.len(), expected.len(), "{found:?} {expected:?}");
    let is_near = |(a, b): (&f64, &f64)| (a - b).abs() <= 1e-9 * (1.0 + b.abs());
    assert!(found.iter().zip(expected).all(is_near), "{found:?} is not {expected:?}");
}

const LOAD: &str = "N1 a b own\nR1 a 0 1k\nR2 b 0 1k";

/// The value of an expression that is drawn with the seed 42 at the first point.
fn drawn(expression: &str) -> f64 {
    let own = module(
        "integer s; real x;",
        &format!("@(initial_step) begin s = 42; x = {expression}; end\nV(b) <+ x;"),
    );
    column(&table(&own, &format!("{LOAD}\n.op")), "v(b)")[0]
}

#[test]
fn every_function_has_the_numbers_of_the_standard() {
    let first = |kind: Distribution, shape| kind.standard(42, shape).0;
    let whole = |kind: Distribution, numbers| f64::from(kind.draw(&mut 42, numbers).0);
    let cases = [
        ("$rdist_uniform(s, -2, 3.5)", 5.5 * first(Distribution::Uniform, 0.0) - 2.0),
        ("$rdist_normal(s, 1.5, 0.25)", 1.5 + 0.25 * first(Distribution::Normal, 0.0)),
        ("$rdist_exponential(s, 0.3)", 0.3 * first(Distribution::Exponential, 0.0)),
        ("$rdist_poisson(s, 7.5)", first(Distribution::Poisson, 7.5)),
        ("$rdist_chi_square(s, 5)", first(Distribution::ChiSquare, 5.0)),
        ("$rdist_t(s, 4)", first(Distribution::Student, 4.0)),
        ("$rdist_erlang(s, 3, 0.6)", 0.6 / 3.0 * first(Distribution::Erlang, 3.0)),
        ("$dist_uniform(s, -20, 30)", whole(Distribution::Uniform, [-20, 30])),
        ("$dist_normal(s, 10, 100)", whole(Distribution::Normal, [10, 100])),
        ("$dist_exponential(s, 50)", whole(Distribution::Exponential, [50, 0])),
        ("$dist_poisson(s, 7)", whole(Distribution::Poisson, [7, 0])),
        ("$dist_chi_square(s, 5)", whole(Distribution::ChiSquare, [5, 0])),
        ("$dist_t(s, 3)", whole(Distribution::Student, [3, 0])),
        ("$dist_erlang(s, 3, 60)", whole(Distribution::Erlang, [3, 60])),
        ("$random(s) / 1e9", whole(Distribution::Any, [0, 0]) / 1e9),
        ("$arandom(s) / 1e9", whole(Distribution::Any, [0, 0]) / 1e9),
        // Without a seed, as in digital code.
        ("$random / 1e9", 0.303_379_748),
        ("$arandom() / 1e9", 0.303_379_748),
        ("$arandom(42) / 1e9", whole(Distribution::Any, [0, 0]) / 1e9),
        ("$random(s) * 0 + $random(s) / 1e9", {
            let (_, second) = whole_between(42, i32::MIN, i32::MAX);
            f64::from(whole_between(second, i32::MIN, i32::MAX).0) / 1e9
        }),
    ];
    for (expression, expected) in cases {
        let found = drawn(expression);
        assert!((found - expected).abs() < 1e-9 * (1.0 + expected.abs()), "{expression}: {found}");
    }
}

/// Four weights with numbers from the first point, which every analysis sees.
#[test]
fn a_number_of_the_first_point_stays() {
    let expected = standard(Distribution::Normal, 9, 0.0, 4);
    for (declarations, seed) in [
        ("integer s;", "s"),
        ("", "9"),
        ("parameter integer p = 9;", "p"),
        ("parameter integer p = -9;", "-9 + 0 * p"),
    ] {
        let body = |last: &str| {
            format!(
                "@(initial_step) begin {} for (i = 0; i < 4; i = i + 1) \
                 w[i] = $rdist_normal({seed}, 0, 1); end\nI(b) <+ (V(b) - 1) * (2 + w[{last}]);",
                if seed == "s" { "s = 9;" } else { "" }
            )
        };
        let own = module(&format!("{declarations} integer i; real w[0:3];"), &body("3"));
        if seed.contains('+') {
            assert!(problems(&own).contains("the seed is an `integer` variable"));
            continue;
        }
        let deck = "N1 a b own\nR1 a 0 1k\nR2 b 0 1\nC1 b 0 1n\nI1 0 b ac 1 dc 0\nV2 c 0 sin(0 1 1meg)\nR3 c 0 1\n\
                    .op\n.dc I1 0 1 0.5\n.tran 1n 20n\n.ac lin 1 1 1\n.hb 1meg 3\n.tf v(b) I1";
        let outcomes = outcomes(&own, deck);
        assert_eq!(outcomes.len(), 6);
        let conductance = 2.0 + expected[3];
        for outcome in outcomes {
            assert_eq!(warnings(&outcome), "", "{seed}");
            let table = table_of(outcome);
            let Some(at) = table.info.variables.iter().position(|one| one.name == "v(b)") else {
                continue;
            };
            let first = table.columns[at][0];
            let expected = conductance / (1.0 + conductance);
            let small = 1.0 / (1.0 + conductance);
            let is_right = [expected, small].iter().any(|value| (first - value).abs() < 1e-6);
            assert!(is_right, "{seed}: {first} {expected}");
        }
    }
}

/// The internal seed belongs to one call in the text, and to one device.
#[test]
fn calls_with_a_constant_seed_have_seeds_of_their_own() {
    let own = module(
        "real x, y; real z = $rdist_uniform(5, 0, 1);
         localparam real q = $rdist_uniform(5, 0, 1);
         analog function real more; input shift; real shift;
             more = shift + $rdist_uniform(5, 0, 1); endfunction",
        "@(initial_step) begin
             x = $rdist_uniform(5, 0, 1); y = $rdist_uniform(5, 0, 1);
             x = x + 10 * more(0); y = y + 10 * more(0);
         end
         V(b) <+ x; V(a) <+ y + 100 * z + 1000 * q;",
    );
    let table = table(&own, "N1 a b own\nR1 a 0 1k\nN2 c d own\nR2 c 0 1k\n.op");
    let [first, second] = standard(Distribution::Uniform, 5, 0.0, 2)[..] else { panic!() };
    for [a, b] in [["v(a)", "v(b)"], ["v(c)", "v(d)"]] {
        assert_all(column(&table, b), &[11.0 * first]);
        assert_all(column(&table, a), &[1101.0 * first + 10.0 * second]);
    }
}

/// A sample every microsecond, in a circuit where many steps are taken back.
#[test]
fn an_event_draws_one_number_whatever_the_steps_are() {
    let own = module(
        "integer s = 3; real x;",
        "@(timer(0.5u, 1u)) x = $rdist_normal(s, 0, 1);\nV(b) <+ transition(x, 0, 1n);",
    );
    let deck = |step: &str| {
        format!(
            "V1 in 0 sin(0 1 1meg 1u)\nN1 a b own\nR1 in a 100\nL1 a c 1u\nD1 c 0 dm\nR2 a 0 1k\n\
             .model dm d is=1e-14 cjo=10p\nR3 b 0 1k\n.tran {step} 9.9u"
        )
    };
    let numbers = standard(Distribution::Normal, 3, 0.0, 10);
    let mut lengths = Vec::new();
    for step in ["1u", "50n", "3n"] {
        let table = table(&own, &deck(step));
        lengths.push(table.columns[0].len());
        for (index, number) in numbers.iter().enumerate() {
            let time = (index as f64 + 0.9) * 1e-6;
            let at = table.columns[0].partition_point(|known| *known < time);
            assert_all(&[column(&table, "v(b)")[at.min(table.columns[0].len() - 1)]], &[*number]);
        }
    }
    assert!(lengths[0] < lengths[2], "{lengths:?}");
}

const NOISE: &str = "V(b) <+ $rdist_uniform(s, 0, 1);";

#[test]
fn outside_of_an_event_each_point_in_time_has_a_number() {
    let own = module("integer s = 7;", NOISE);
    let deck = format!("{LOAD}\n.tran 1n 20n");
    let run = || {
        let outcome = outcomes(&own, &deck).remove(0);
        assert!(warnings(&outcome).contains("a new one at every point in time"));
        table_of(outcome)
    };
    let table = run();
    let found = column(&table, "v(b)");
    // The first point in time has that of the operating point, which uses up none.
    let numbers = standard(Distribution::Uniform, 7, 0.0, found.len() - 1);
    assert_all(&found[1..], &numbers);
    assert_all(&found[..1], &numbers[..1]);
    assert_eq!(run().columns, table.columns);
}

/// All points at rest share one number, also the small signals around it.
#[test]
fn points_at_rest_use_up_no_number() {
    let own = module(
        "integer s = 7; real g, h;",
        "g = $rdist_uniform(s, 1, 2); if (V(b) > 0.1) h = $random(s); \
         I(b) <+ g * V(b) + $rdist_uniform(s, 0, 1);",
    );
    let deck = "N1 a b own\nR1 a 0 1k\nI1 0 b dc 2 ac 1\n.op\n.dc I1 1 3 1\n.ac lin 1 1 1";
    let [g, _, shift] = standard(Distribution::Uniform, 7, 0.0, 3)[..] else { panic!() };
    let mut outcomes = outcomes(&own, deck).into_iter();
    let mut next = || column(&table_of(outcomes.next().unwrap()), "v(b)").to_vec();
    assert_all(&next(), &[(2.0 - shift) / (1.0 + g)]);
    assert_all(&next(), &[1.0, 2.0, 3.0].map(|current| (current - shift) / (1.0 + g)));
    // The real and the imaginary part.
    assert_all(&next(), &[1.0 / (1.0 + g), 0.0]);
}

/// Points of `.step`, which run on several threads, begin with the same seed.
#[test]
fn every_point_of_a_sweep_has_the_same_numbers() {
    let own = module(
        "parameter integer seed = 3; parameter real sigma = 1; integer s; real x;",
        "@(initial_step) s = seed;\n@(timer(1n, 1n)) x = sigma * $rdist_normal(s, 0, 1);\nV(b) <+ x;",
    );
    let deck = format!("{LOAD}\n.param q=1 k=3\n.step param q 1 8 1\n.tran 0.2n 5.5n");
    let deck = deck.replace("N1 a b own", "N1 a b own sigma={q} seed={k}");
    let numbers = standard(Distribution::Normal, 3, 0.0, 5);
    let points = points("own.va", &own, &deck);
    assert_eq!(points.len(), 8);
    for (index, point) in points.into_iter().enumerate() {
        let table = table_of(point.analyses.into_iter().next().unwrap());
        let scale = (index + 1) as f64;
        let expected: Vec<f64> = numbers.iter().map(|number| scale * number).collect();
        let found = levels(&table, "v(b)");
        assert_all(&found[1..], &expected);
    }
}

/// The mean may follow a voltage, and Newton's method knows how the number goes with it.
#[test]
fn a_number_moves_with_its_mean_only() {
    let own = module(
        "integer s; real x;",
        "s = 5; x = $rdist_normal(s, V(a), 0.5); V(b) <+ ddx(x, V(a)) + 10 * x;",
    );
    let table = table(&own, "V1 a 0 2\nN1 a b own\nR2 b 0 1k\n.op");
    let number = Distribution::Normal.standard(5, 0.0).0;
    assert_all(column(&table, "v(b)"), &[1.0 + 10.0 * (2.0 + 0.5 * number)]);
}

#[test]
fn periodic_analyses_refuse_numbers_that_change() {
    let own = module("integer s = 7;", NOISE);
    for analysis in [".pss 1meg 1u b 16 3", ".hb 1meg 3"] {
        let deck = format!("{LOAD}\nV2 c 0 sin(0 1 1meg)\nR3 c 0 1\n{analysis}");
        let outcome = outcomes(&own, &deck).remove(0);
        let error = outcome.error.unwrap_or_else(|| panic!("{analysis}")).to_string();
        assert!(error.contains("variables that keep their values"), "{error}");
    }
}

#[test]
fn wrong_arguments_have_a_message() {
    let cases = [
        ("$rdist_normal(s, 0)", "VA012", "takes 3 to 4 arguments"),
        ("$rdist_normal(s, 0, 1, \"global\")", "VA007", "for random numbers in a `paramset`"),
        ("$arandom(s, \"instance\")", "VA007", "for random numbers in a `paramset`"),
        ("$arandom(s, \"other\")", "VA012", "\"global\" or \"instance\""),
        ("$random(s, \"global\")", "VA012", "takes 0 to 1 arguments"),
        ("$dist_normal(s, 0, 1, \"global\")", "VA012", "takes 3 arguments"),
        ("$rdist_normal(r, 0, 1)", "VA012", "the seed is an `integer`"),
        ("$rdist_normal(1.5, 0, 1)", "VA012", "the seed is an `integer`"),
        ("$rdist_normal(V(a), 0, 1)", "VA012", "the seed is an `integer`"),
        ("$rdist_normal(a, 0, 1)", "", "must be a variable, a parameter or a constant"),
        ("$rdist_uniform(s, 1, 1)", "", "the start of a uniform distribution"),
        ("$rdist_exponential(s, 0)", "", "the mean of a random number must be above zero"),
        ("$rdist_poisson(s, -1)", "", "the mean of a random number must be above zero"),
        ("$rdist_poisson(s, 501)", "", "500 at most"),
        ("$rdist_chi_square(s, 0)", "", "the degrees of freedom of a random number must"),
        ("$rdist_t(s, 2.5)", "", "must be a whole number"),
        ("$rdist_erlang(s, 0, 1)", "", "the number of stages of a random number must"),
        ("$rdist_erlang(s, 2, 0)", "", "the mean of a random number must be above zero"),
        ("$dist_poisson(s, 0)", "", "the mean of a random number must be above zero"),
    ];
    for (expression, code, message) in cases {
        let own = module("integer s; real r, x;", &format!("s = 1; x = {expression}; V(b) <+ x;"));
        let found = problems(&own);
        assert!(found.contains(code) && found.contains(message), "{expression}\n{found}");
    }
    let own = module("integer s; parameter real p = $rdist_normal(s, 0, 1);", "V(b) <+ p;");
    assert!(!problems(&own).is_empty());
    let own = module("parameter real p = $random;", "V(b) <+ p;");
    assert!(problems(&own).contains("needs a seed in a declaration"));
    let own = module("integer s;", "s = V(a) * 1000; V(b) <+ $random(s);");
    let found = problems(&own);
    assert!(found.contains("the seed of a random number changes with the solution"), "{found}");
}

/// How often a loop draws may depend on the solution, but not the seed that is kept for the next point.
#[test]
fn a_loop_that_follows_the_solution_does_not_hide_a_kept_seed() {
    let own = |first: &str, after: &str| {
        let body = "x = 0; n = 0; while (x < V(a) && n < 9) begin \
                    x = x + $rdist_uniform(s, 0, 1); n = n + 1; end";
        module("integer s = 5; integer n; real x;", &format!("{first} {body} {after} V(b) <+ x;"))
    };
    let found = problems(&own("", ""));
    assert!(found.contains("a random number for every point in a loop"), "{found}");
    // With a seed of its own, each evaluation has the same numbers, in the loop and after it.
    let numbers = standard(Distribution::Uniform, 5, 0.0, 9);
    let mut sum = 0.0;
    let count = numbers.iter().take_while(|number| (sum < 2.0, sum += *number).0).count();
    let after = own("s = 5;", "x = x + 10 * $rdist_uniform(s, 0, 1);");
    let outcome = outcomes(&after, "V1 a 0 2\nN1 a b own\nR2 b 0 1k\n.tran 1n 2n").remove(0);
    assert_eq!(warnings(&outcome), "");
    let expected = numbers[..count].iter().sum::<f64>() + 10.0 * numbers[count];
    let table = table_of(outcome);
    assert!(column(&table, "v(b)").iter().all(|value| (value - expected).abs() < 1e-9));
}

/// Arguments that turn wrong during a simulation end it.
#[test]
fn a_mean_that_becomes_negative_ends_the_analysis() {
    let own = module(
        "integer s = 1; real x;",
        "@(timer(1n, 1n)) x = $rdist_exponential(s, V(a));\nV(b) <+ x;",
    );
    let deck = "V1 a 0 pwl(0 1 5n -1)\nN1 a b own\nR2 b 0 1k\n.tran 0.1n 5n";
    let error = outcomes(&own, deck).remove(0).error.unwrap().to_string();
    assert!(error.contains("the mean of a random number must be above zero"), "{error}");
}

/// In a module with a digital half, both halves have the same generator. A `genvar` loop repeats one
/// call.
#[test]
fn both_halves_of_a_module_draw_the_same_numbers() {
    let own = "`include \"disciplines.vams\"\n`timescale 1ns/1ps\nmodule m(a, b);\ninout a, b;\n\
         electrical a, b;\nparameter integer seed = -4;\ngenvar k;\ninteger s, t; reg clk; real d, x;\n\
         real w[0:2];\ninitial begin t = -4; clk = 0; d = 0; end\nalways #5 clk = ~clk;\n\
         always @(posedge clk) d = $dist_normal(t, 0, 1000);\nanalog begin\n\
         @(initial_step) begin s = seed; \
         for (k = 0; k < 3; k = k + 1) w[k] = $rdist_uniform(seed, 0, 1); end\n\
         @(posedge clk) x = $dist_normal(s, 0, 1000);\n\
         V(a) <+ (x - d) / 1000; V(b) <+ w[0] + 10 * w[1] + 100 * w[2] + 0 * x;\nend\nendmodule\n";
    let deck = format!("{LOAD}\n.tran 1n 60n");
    let mut points = points("own.vams", own, &deck);
    let table = table_of(points.remove(0).analyses.remove(0));
    let w = standard(Distribution::Uniform, -4, 0.0, 3);
    assert_all(&levels(&table, "v(b)"), &[w[0] + 10.0 * w[1] + 100.0 * w[2]]);
    // The halves see an edge at the same point.
    assert_all(&levels(&table, "v(a)"), &[0.0]);
    let (_, loaded) = load("own.vams", &own.replace("s = seed;", "").replace("(s,", "(t,"), LOAD);
    let found: String = loaded.diagnostics.iter().map(|one| one.message.clone()).collect();
    assert!(found.contains("`t`"), "{found}");
}
