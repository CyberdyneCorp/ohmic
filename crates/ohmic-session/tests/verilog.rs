//! Models in Verilog-A: they give what built-in devices with the same equations give, in
//! every analysis, and what else they can do in a netlist.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::collections::BTreeMap;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_results::Table;
use ohmic_session::{
    AnalysisOutcome, BatchSettings, LoadContext, Loaded, NetlistFiles, PointOutcome, Session,
};

const PARTS: &str = include_str!("verilog/parts.va");
const MOS: &str = include_str!("verilog/mos.va");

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

/// Reads a netlist without title and end, with `own.va` beside the common models.
fn load(own: &str, netlist: &str) -> (Option<Session>, Loaded) {
    let files = [("parts.va", PARTS), ("mos.va", MOS), ("own.va", own)];
    let files = files.map(|(name, text)| (PathBuf::from(name), text.to_owned()));
    let files = Arc::new(Memory(files.into()));
    let context = LoadContext { files, ..LoadContext::default() };
    Session::parse_in("deck.cir".into(), format!("test\n{netlist}\n.end\n"), &[], context)
}

/// The code, message and place of every diagnostic.
fn problems(own: &str, netlist: &str) -> Vec<String> {
    let loaded = load(own, netlist).1;
    let show = |found: &ohmic_base::Diagnostic| {
        let source = &loaded.sources[found.span.source.0 as usize];
        let (line, column) = found.span.line_column(&source.text);
        format!("{} {} {}:{line}:{column}", found.code, found.message, source.path.display())
    };
    loaded.diagnostics.iter().map(show).collect()
}

fn run(own: &str, netlist: &str) -> Vec<PointOutcome> {
    let (session, loaded) = load(own, netlist);
    let session = session.unwrap_or_else(|| panic!("{netlist}\n{:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    session.run_all(&BatchSettings::new(&cancel)).unwrap()
}

/// Runs the only analysis of a netlist that has one point.
fn run_one(own: &str, netlist: &str) -> AnalysisOutcome {
    let mut point = run(own, netlist).remove(0);
    assert!(point.error.is_none(), "{:?}", point.error);
    point.analyses.remove(0)
}

/// The first of the operating points or the last value of a column.
fn last(outcome: &AnalysisOutcome, name: &str) -> f64 {
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    *column(&outcome.tables[0], name).last().unwrap()
}

/// A column by its name, with real and imaginary parts in turn.
fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let names = || table.info.variables.iter().map(|variable| variable.name.as_str());
    let at = names().position(|known| known == name);
    let at = at.unwrap_or_else(|| panic!("no {name} in {:?}", names().collect::<Vec<_>>()));
    &table.columns[at]
}

fn assert_close(found: f64, expected: f64, tolerance: f64) {
    let is_close = (found - expected).abs() <= tolerance * expected.abs();
    assert!(is_close, "{found:e} is not {expected:e}");
}

/// Two decks with the same circuit: built-in devices, and those of the models. Each line
/// is an element with the name of its twin's model.
fn twins(lines: &[(&str, &str)], common: &str) -> [String; 2] {
    let models = ".hdl parts.va\n.hdl mos.va\n.model rm va_resistor\n.model cm va_capacitor\n\
                  .model lm va_inductor\n.model sm va_coil\n";
    let built_in: Vec<&str> = lines.iter().map(|(line, _)| *line).collect();
    let own: Vec<&str> = lines.iter().map(|(_, line)| *line).collect();
    [format!("{}\n{common}", built_in.join("\n")), format!("{models}{}\n{common}", own.join("\n"))]
}

/// The value of a column at the points of another table, on straight lines.
fn sampled(table: &Table, name: &str, points: &[f64]) -> Vec<f64> {
    let (scale, values) = (&table.columns[0], column(table, name));
    let at = |point: &f64| {
        let after = scale.partition_point(|known| known < point).clamp(1, scale.len() - 1);
        let (x0, x1) = (scale[after - 1], scale[after]);
        let (y0, y1) = (values[after - 1], values[after]);
        y0 + (y1 - y0) * (point - x0) / (x1 - x0)
    };
    points.iter().map(at).collect()
}

/// Checks that two tables have the same values in the columns that both have, within a
/// share of the largest value. Returns how many columns that were.
fn compare(first: &Table, second: &Table, tolerance: f64) -> usize {
    let mut count = 0;
    let is_time = first.info.analysis == "tran" && first.info.variables[0].name == "time";
    for (index, variable) in first.info.variables.iter().enumerate() {
        let name = variable.name.as_str();
        let has_name = |other: &ohmic_results::Variable| other.name == name;
        if !second.info.variables.iter().any(has_name) || (is_time && index == 0) {
            continue;
        }
        let values = column(first, name);
        let others = if is_time {
            sampled(second, name, &first.columns[0])
        } else {
            column(second, name).to_vec()
        };
        let what = format!("{} {name}", first.info.analysis);
        assert_eq!(values.len(), others.len(), "{what}");
        let largest = values.iter().fold(0.0, |largest: f64, value| largest.max(value.abs()));
        for (value, other) in values.iter().zip(&others) {
            let error = (value - other).abs();
            assert!(error <= tolerance * largest + 1e-15, "{what}: {value:e} {other:e}");
        }
        count += 1;
    }
    count
}

/// An amplifier with every kind of device, biased so that all of them conduct.
const AMPLIFIER: [(&str, &str); 14] = [
    (
        ".model dm d is=2e-15 n=1.1 rs=3 cjo=2p vj=0.7 m=0.4 fc=0.45 tt=2n kf=1e-15 af=1.2",
        ".model dm va_diode is=2e-15 n=1.1 rs=3 cjo=2p vj=0.7 m=0.4 fc=0.45 tt=2n kf=1e-15 af=1.2",
    ),
    (
        ".model nm nmos level=1 vto=0.6 kp=80u gamma=0.4 phi=0.65 lambda=0.03 is=1e-15 \
         cgso=0.3n cgdo=0.3n cgbo=0.5n",
        ".model nm va_mos1 vto=0.6 kp=80u gamma=0.4 phi=0.65 lambda=0.03 is=1e-15 \
         cgso=0.3n cgdo=0.3n cgbo=0.5n",
    ),
    ("R1 in g 1k", "NR1 in g rm"),
    ("Rd dd d 5k", "NRd dd d rm r=5k"),
    ("M1 d g s 0 nm w=20u l=1u", "NM1 d g s 0 nm w=20u l=1u"),
    ("Rs s 0 100", "NRs s 0 rm r=100"),
    ("Cc d x 20p", "NCc d x cm c=20p"),
    ("Lx x y 10u", "NLx x y lm l=10u"),
    ("Rb dd y 4k", "NRb dd y rm r=4k"),
    ("D1 y 0 dm", "ND1 y 0 dm"),
    ("Ry y 0 2k m=2", "NRy y 0 rm r=2k m=2"),
    ("Ly y z 1u", "NLy y z sm l=1u"),
    ("Rout z out 50", "NRout z out rm r=50"),
    ("Cout out 0 1p", "NCout out 0 cm"),
];

/// The sources of the amplifier.
const SOURCES: &str = ".options reltol=1e-6\nVdd dd 0 3\n\
    Vin in 0 dc 1.1 ac 1 sin(1.1 0.2 1meg) distof1 0.01 portnum 1 z0 50\n\
    Vo out 0 dc 0 portnum 2 z0 75\n";

/// Runs an analysis on both twins, and compares all tables.
fn compare_amplifier(analysis: &str, tolerance: f64) {
    let decks = twins(&AMPLIFIER, &format!("{SOURCES}{analysis}"));
    let [first, second] = decks.map(|deck| run_one("", &deck));
    assert!(first.error.is_none() && second.error.is_none(), "{analysis}: {:?}", second.error);
    assert_eq!(first.tables.len(), second.tables.len(), "{analysis}");
    // Estimates of errors are rounding.
    let tables = first.tables.iter().zip(&second.tables);
    let tables = tables.filter(|(first, _)| !first.info.analysis.contains("error"));
    let count: usize = tables.map(|(first, second)| compare(first, second, tolerance)).sum();
    assert!(count > 1, "{analysis} compares nothing");
}

#[test]
fn a_condition_on_the_solution_needs_no_variable() {
    let own = "`include \"disciplines.vams\"
        module pick(p, n); inout p, n; electrical p, n;
        analog if (V(p, n) > 1) I(p, n) <+ 2m; else I(p, n) <+ 1m;
        endmodule";
    let netlist = ".hdl own.va\n.model x pick\nV1 a 0 5\nN1 a 0 x\n.op";
    assert!((last(&run_one(own, netlist), "i(v1)") + 2e-3).abs() < 1e-9);
}

#[test]
fn operating_points_and_sweeps_are_those_of_built_in_devices() {
    compare_amplifier(".op", 1e-6);
    compare_amplifier(".dc vin 0 3 0.1", 1e-6);
    compare_amplifier(".tf v(d) vin", 1e-6);
    // `$vt` and the noise use slightly different constants of nature.
    compare_amplifier(".noise v(d) vin dec 3 10 100meg", 2e-5);
}

#[test]
fn small_signals_are_those_of_built_in_devices() {
    compare_amplifier(".ac dec 5 1k 1g", 1e-6);
    compare_amplifier(".pz in 0 d 0 vol pz", 1e-5);
    compare_amplifier(".sp dec 3 1meg 1g", 1e-6);
    compare_amplifier(".disto dec 3 100k 10meg", 1e-4);
}

#[test]
fn waveforms_are_those_of_built_in_devices() {
    compare_amplifier(".tran 5n 3u 0 5n", 1e-3);
    compare_amplifier(".pss 1meg 0 d 64 10", 1e-3);
    compare_amplifier(".hb 1meg 8", 1e-4);
}

#[test]
fn sensitivities_are_those_of_built_in_devices() {
    let decks = twins(&AMPLIFIER, &format!("{SOURCES}.sens v(d)"));
    let [first, second] = decks.map(|deck| run_one("", &deck));
    let value = |outcome: &AnalysisOutcome, name: &str| last(outcome, name);
    for (name, own) in [
        ("vdd", "vdd"),
        ("rd", "nrd_r"),
        ("rs", "nrs_r"),
        ("m1_w", "nm1_w"),
        ("m1_l", "nm1_l"),
        ("m1:vto", "nm1:vto"),
        ("m1:kp", "nm1:kp"),
        ("m1:gamma", "nm1:gamma"),
        ("m1:lambda", "nm1:lambda"),
    ] {
        assert_close(value(&second, own), value(&first, name), 1e-4);
    }
}

#[test]
fn a_change_of_temperature_acts_like_in_built_in_devices() {
    let lines = [
        (
            ".model dm d is=2e-15 n=1.1 rs=3 eg=1.1 xti=2.5",
            ".model dm va_diode is=2e-15 n=1.1 rs=3 eg=1.1 xti=2.5",
        ),
        ("D1 a 0 dm", "ND1 a 0 dm"),
        ("D2 b 0 dm temp=80", "ND2 b 0 dm temp=80"),
        ("D3 c 0 dm dtemp=20", "ND3 c 0 dm dtemp=20"),
        ("R4 d 0 1k tc1=1m", "NR4 d 0 rm tc1=1m"),
    ];
    let sources = "I1 0 a 1m\nI2 0 b 1m\nI3 0 c 1m\nI4 0 d 1m\n.options reltol=1e-6\n";
    for analysis in [".op", ".dc temp -40 120 20", ".temp 100\n.op"] {
        let decks = twins(&lines, &format!("{sources}{analysis}"));
        let [first, second] = decks.map(|deck| run_one("", &deck));
        assert!(compare(&first.tables[0], &second.tables[0], 1e-6) >= 4, "{analysis}");
    }
}

#[test]
fn an_element_has_one_temperature() {
    let deck = ".hdl parts.va\n.model dm va_diode\nV1 a 0 0.5\nN1 a 0 dm temp=50 dtemp=10\n.op";
    let found = problems("", deck);
    assert_eq!(found, ["E0614 n1: give either `temp` or `dtemp`, not both deck.cir:5:1"]);
}

/// A supply far above the knee needs `$limit`.
#[test]
fn a_limited_junction_converges_from_far_away() {
    let deck = ".hdl parts.va\n.model dm va_diode\nV1 a 0 100\nR1 a b 1\nN1 b 0 dm\n.op";
    let found = run_one("", deck);
    let twin = run_one("", "V1 a 0 100\nR1 a b 1\nD1 b 0 dm\n.model dm d\n.op");
    assert_close(last(&found, "v(b)"), last(&twin, "v(b)"), 1e-6);
}

#[test]
fn copies_multiply_currents_and_what_is_measured() {
    let deck = ".hdl parts.va\n.model rm va_resistor r=1k\n.subckt cell x\nN1 x 0 rm m=2\n.ends\n\
                Xc a cell m=3\nV1 a 0 1\nN9 a 0 rm\n.save v(a) i(v1) @n.xc.n1[power] @n.xc.n1[r] \
                @n9[power] @n9[tc1]\n.op";
    let outcome = run_one("", deck);
    assert_close(last(&outcome, "i(v1)"), -7e-3, 1e-9);
    assert_close(last(&outcome, "@n.xc.n1[power]"), 6e-3, 1e-9);
    assert_eq!(last(&outcome, "@n.xc.n1[r]"), 1000.0);
    assert_close(last(&outcome, "@n9[power]"), 1e-3, 1e-9);
    assert_eq!(last(&outcome, "@n9[tc1]"), 0.0);
}

#[test]
fn parallel_devices_have_independent_noise() {
    let models = ".hdl parts.va\n.model dm va_diode kf=1e-15\nV1 a 0 0.6 ac 1\n";
    let noise = |devices: &str| {
        let deck = format!("{models}{devices}\nH1 out 0 V1 1\n.noise v(out) V1 dec 1 1 1e6");
        let outcome = run_one("", &deck);
        assert!(outcome.error.is_none(), "{:?}", outcome.error);
        column(&outcome.tables[0], "onoise_spectrum").to_vec()
    };
    let [counted, listed] = [noise("N1 a 0 dm m=2"), noise("N1 a 0 dm\nN2 a 0 dm")];
    assert!(counted.len() >= 7 && counted.iter().all(|value| *value > 0.0));
    counted.iter().zip(&listed).for_each(|(a, b)| assert_close(*a, *b, 1e-9));
}

/// The grading coefficient of a diode is `m` as well, but only its model can set it.
#[test]
fn m_at_an_element_counts_devices_unless_the_module_declares_it_for_elements() {
    let deck = ".hdl parts.va\n.model dm va_diode m=0.4 cjo=1p\nV1 a 0 0.6\nV2 b 0 0.6\n\
                N1 a 0 dm\nN2 b 0 dm m=3\n.save i(v1) i(v2) @n2[m]\n.op";
    let outcome = run_one("", deck);
    assert_close(last(&outcome, "i(v2)"), 3.0 * last(&outcome, "i(v1)"), 1e-9);
    assert_eq!(last(&outcome, "@n2[m]"), 3.0);

    for (attribute, expected) in [("", -3e-3), ("(* type=\"instance\" *) ", -4e-3)] {
        let declaration = format!("{attribute}parameter real m = 0;");
        let own = module(&declaration, "I(p, n) <+ m * V(p, n) / 1k;");
        let outcome = run_one(&own, ".hdl own.va\n.model m own\nN1 a 0 m m=3\nV1 a 0 1\n.op");
        assert_close(last(&outcome, "i(v1)"), expected, 1e-9);
    }
}

/// A model around some statements between two nodes, with a conductance that keeps the
/// matrix regular.
fn module(declarations: &str, body: &str) -> String {
    format!(
        "`include \"constants.vams\"\n`include \"disciplines.vams\"\n\
         module own(p, n);\ninout p, n;\nelectrical p, n;\n{declarations}\n\
         analog begin\nI(p, n) <+ V(p, n) / 1k;\n{body}\nend\nendmodule\n"
    )
}

/// The start of a deck for the model of [`module`].
const OWN: &str = ".hdl own.va\n.model m own\nN1 a 0 m\n";

#[test]
fn what_models_write_belongs_to_the_result() {
    let own =
        module("integer count;", "$strobe(\"%m: v=%g\", V(p, n)); $display(\"i=%.2e\", I(p, n));");
    let own = own.replace("integer count;", "");
    let outcome = run_one(&own, &format!("{OWN}V1 a 0 2\n.op"));
    assert_eq!(outcome.texts, ["n1: v=2", "i=2.00e-03"]);
    let outcome = run_one(&own, &format!("{OWN}V1 a 0 2\n.dc v1 0 2 1"));
    let texts: Vec<&str> = outcome.texts.iter().map(String::as_str).step_by(2).collect();
    assert_eq!(texts, ["n1: v=0", "n1: v=1", "n1: v=2"]);
    // At every accepted step, but not when iteration only passes.
    let outcome = run_one(&own, &format!("{OWN}V1 a 0 sin(0 1 1k)\n.tran 10u 1m"));
    assert_eq!(outcome.texts.len(), 2 * outcome.tables[0].rows());
}

#[test]
fn a_monitor_speaks_only_of_changes() {
    let own = module("", "$monitor(\"%d\", V(p, n) > 1.5);");
    let outcome = run_one(&own, &format!("{OWN}V1 a 0 2\n.dc v1 0 4 1"));
    let texts: Vec<&str> = outcome.texts.iter().map(|text| text.trim()).collect();
    assert_eq!(texts, ["0", "1"]);
}

#[test]
fn the_first_step_is_an_event() {
    let own = module("", "@(initial_step) $strobe(\"begin at %g K\", $temperature);");
    let outcome = run_one(&own, &format!("{OWN}V1 a 0 2\n.dc v1 1 4 1"));
    assert_eq!(outcome.texts, ["begin at 300.15 K"]);
}

#[test]
fn models_can_warn_fail_and_end_an_analysis() {
    let own = module("", "if (V(p, n) > 2.5) $warning(\"high\");");
    let outcome = run_one(&own, &format!("{OWN}V1 a 0 2\n.dc v1 0 4 1"));
    let warnings: Vec<String> = outcome.warnings.iter().map(ToString::to_string).collect();
    assert_eq!(warnings, ["`n1`: high"]);

    let own = module("", "if (V(p, n) > 2.5) $error(\"too high\");");
    let outcome = run_one(&own, &format!("{OWN}V1 a 0 2\n.dc v1 0 4 1"));
    // The same text is not told twice.
    let failures = outcome.warnings.iter().filter(|warning| warning.is_failure());
    assert_eq!((failures.count(), outcome.tables[0].rows()), (1, 5));
    assert!(outcome.error.is_none(), "{:?}", outcome.error);

    let own = module("", "if (V(p, n) > 2.5) $fatal(0, \"too high\");");
    let outcome = run_one(&own, &format!("{OWN}V1 a 0 2\n.dc v1 0 4 1"));
    let error = outcome.error.unwrap().to_string();
    assert!(error.contains("n1") && error.contains("too high"), "{error}");
    assert_eq!(outcome.tables[0].rows(), 4);

    let own = module("", "if (V(p, n) > 2.5) $finish;");
    let outcome = run_one(&own, &format!("{OWN}V1 a 0 2\n.dc v1 0 9 1"));
    assert!(outcome.error.is_none() && outcome.tables[0].complete);
    assert_eq!((outcome.tables[0].rows(), outcome.texts.len()), (4, 1));
    let outcome = run_one(&own, &format!("{OWN}V1 a 0 pwl(0 0 1m 5)\n.tran 10u 1m"));
    let end = *outcome.tables[0].columns[0].last().unwrap();
    assert!((0.5e-3..0.53e-3).contains(&end), "{end}");
}

#[test]
fn a_model_can_ask_for_short_steps() {
    let deck = format!("{OWN}V1 a 0 sin(0 1 1)\n.tran 0.1 1 0 0.1");
    let own = module("", "$bound_step(V(p, n) > 0.5 ? 1m : 1);");
    let outcome = run_one(&own, &deck);
    let (times, values) = (&outcome.tables[0].columns[0], column(&outcome.tables[0], "v(a)"));
    let steps = times.windows(2).zip(values).filter(|(_, value)| **value > 0.5);
    let longest = steps.map(|(pair, _)| pair[1] - pair[0]).fold(0.0, f64::max);
    assert!((0.99e-3..=1.001e-3).contains(&longest), "{longest}");
    let outcome = run_one(&module("", "$bound_step(-1);"), &deck);
    assert!(outcome.error.unwrap().to_string().contains("time steps of -1 s"));
    // With such steps the analysis would never end.
    let outcome = run_one(&module("", "$bound_step(1e-30);"), &deck);
    assert!(outcome.error.unwrap().to_string().contains("time steps of 1e-30 s, shorter than"));
}

/// An integral is an unknown that starts at its initial value, with an operating point
/// and without one.
#[test]
fn integrals_start_at_their_initial_value() {
    let own = module("electrical q;", "V(q) <+ idt(V(p, n), 3); I(p, n) <+ 0 * V(q);");
    for uic in ["", " uic"] {
        let deck = format!("{OWN}V1 a 0 2\n.tran 10m 1 0 10m{uic}");
        let outcome = run_one(&own, &deck);
        let values = column(&outcome.tables[0], "v(n1#q)");
        assert_close(*values.last().unwrap(), 5.0, 1e-6);
        assert!((values[0] - 3.0).abs() < 0.05, "{uic}: {}", values[0]);
    }
}

#[test]
fn filters_have_the_response_of_their_polynomials() {
    let own = module(
        "electrical q, r;",
        "V(q) <+ laplace_nd(V(p, n), {1}, {1, 1m, 1u}); V(r) <+ laplace_np(V(p, n), {2}, {-1k, 0});",
    );
    let deck = format!("{OWN}V1 a 0 dc 1 ac 1\n.ac lin 1 159.154943 159.154943");
    let outcome = run_one(&own, &deck);
    let w: f64 = 2.0 * std::f64::consts::PI * 159.154_943;
    // 1 / (1 - w^2 1u + j w 1m)
    let (re, im) = (1.0 - w * w * 1e-6, w * 1e-3);
    let size = re * re + im * im;
    let found = column(&outcome.tables[0], "v(n1#q)");
    assert!((found[0] - re / size).abs() < 1e-6 && (found[1] + im / size).abs() < 1e-6);
    // 2 / (1 + j w / 1k)
    let (re, im) = (1.0, w / 1e3);
    let size = (re * re + im * im) / 2.0;
    let found = column(&outcome.tables[0], "v(n1#r)");
    assert!((found[0] - re / size).abs() < 1e-6 && (found[1] + im / size).abs() < 1e-6);
}

#[test]
fn noise_can_follow_a_table_and_be_correlated() {
    let own = module("electrical x;", "I(p, n) <+ noise_table({1, 4e-18, 100, 1e-18}, \"table\");");
    let deck = format!("{OWN}V1 b 0 1\nR1 b a 1k\n.noise v(a) v1 lin 2 1 50.5");
    let outcome = run_one(&own.replace("electrical x;", ""), &deck);
    let density = column(&outcome.tables[0], "onoise_spectrum");
    let resistor: f64 = 4.0 * 1.380_649e-23 * 300.15 / 1e3;
    for (found, power) in density.iter().zip([4e-18, 2.5e-18]) {
        assert_close(*found, 500.0 * (power + resistor).sqrt(), 1e-5);
    }
    // One source on two branches: its parts add up before they are squared.
    let own = module(
        "real noise;",
        "noise = white_noise(1e-18, \"both\"); I(p, n) <+ noise; I(p, n) <+ 2 * noise;",
    );
    let deck = deck.replace("lin 2 1 50.5", "lin 1 1 1");
    let found = last(&run_one(&own, &deck), "onoise_spectrum");
    assert_close(found, 500.0 * (9e-18 + resistor).sqrt(), 1e-5);
}

/// PSP gives flicker noise a negative power when its channel is reversed.
#[test]
fn a_negative_power_of_noise_counts_as_positive() {
    let density = |power: &str| {
        let body = format!("I(p, n) <+ {power};");
        let deck = format!("{OWN}V1 b 0 1\nR1 b a 1k\n.noise v(a) v1 lin 1 1 1");
        last(&run_one(&module("", &body), &deck), "onoise_spectrum")
    };
    for (negative, positive) in [
        ("white_noise(-1e-18)", "white_noise(1e-18)"),
        ("flicker_noise(-1e-18, 1)", "flicker_noise(1e-18, 1)"),
    ] {
        assert_close(density(negative), density(positive), 1e-12);
    }
}

/// The standard converts a value to the type that the model declares.
#[test]
fn a_fraction_for_a_whole_parameter_is_rounded_with_a_warning() {
    let own = module("parameter integer count = 1;", "I(p, n) <+ count * V(p, n);");
    let deck = |card: &str, element: &str| {
        format!(".hdl own.va\n.model m own {card}\nN1 a 0 m {element}\nV1 a 0 1\n.op")
    };
    for (card, element) in [("count=2.6", ""), ("", "count=2.6")] {
        assert_close(last(&run_one(&own, &deck(card, element)), "i(v1)"), -3.001, 1e-12);
        let found = problems(&own, &deck(card, element));
        assert!(found.len() == 1 && found[0].contains("2.6 is rounded to 3"), "{found:?}");
    }
}

#[test]
fn parameters_may_be_lists_and_texts_and_have_limits() {
    let own = module(
        "parameter real g[0:1] = {1m, 2m};\nparameter string kind = \"sum\" from {\"sum\", \"first\"};\n\
         parameter integer n = 1 from [1:4];",
        "I(p, n) <+ (kind == \"sum\" ? g[0] + g[1] : g[0]) * V(p, n);",
    );
    // The name of the terminal is taken, so the parameter needs another one.
    let own = own.replace("integer n = 1", "integer count = 1");
    let own = own.replace("parameter integer", "parameter size = 1;\nparameter integer");
    let current = |card: &str| {
        let deck = format!(".hdl own.va\n.model m own {card}\nN1 a 0 m\nV1 a 0 1\n.op");
        -last(&run_one(&own, &deck), "i(v1)")
    };
    assert_close(current(""), 4e-3, 1e-9);
    assert_close(current("g=(3m,4m)"), 8e-3, 1e-9);
    assert_close(current("g=[3m 4m] kind=\"first\""), 4e-3, 1e-9);
    let wrong = |card: &str| {
        problems(&own, &format!(".hdl own.va\n.model m own {card}\nN1 a 0 m\nV1 a 0 1\n.op"))
    };
    for (card, part) in [
        ("g=1", "`g` takes 2 values, not 1"),
        ("size=1.5", "it must be a whole number"),
        ("count=7", "`count` is out of its range (own.va:9:"),
        ("kind=\"last\"", "`kind` is out of its range"),
        ("kind=3", "needs a text in double quotes"),
        ("other=3", "`own` has no parameter `other`"),
    ] {
        let found = wrong(card);
        assert!(found.len() == 1 && found[0].contains(part), "{card}: {found:?}");
    }
}

/// BSIM-SOI takes `gmbs` for its noise from a body that it ties to the source.
#[test]
fn a_derivative_keeps_joined_nodes_apart() {
    let own = module(
        "electrical b, e; real i, by_b, by_n, by_e;",
        "V(b, n) <+ 0;
         V(e) <+ 0;
         i = 1m * V(p, n) + 3m * $limit(V(b, n), \"pnjlim\", 25m, 0.6) + 5m * V(e);
         by_b = ddx(i, V(b));
         by_n = ddx(i, V(n));
         by_e = ddx(i, V(e));
         I(p, n) <+ i + by_b + 10 * by_n + 100 * by_e;",
    );
    let outcome = run_one(&own, &format!("{OWN}V1 a 0 1\n.op"));
    assert_close(last(&outcome, "i(v1)"), -(1e-3 + 1e-3 + 3e-3 - 40e-3 + 500e-3), 1e-9);
}

/// Nodes that nothing but a short between them holds are no unknowns, also if `ddx` names them.
#[test]
fn a_derivative_by_a_joined_pair_without_currents_needs_no_unknown() {
    let own = module(
        "electrical x, y; real i;",
        "V(x, y) <+ 0;
         i = 1m * V(p, n) + 2m * V(x, y);
         I(p, n) <+ i + ddx(i, V(x));",
    );
    let outcome = run_one(&own, &format!("{OWN}V1 a 0 1\n.tran 1n 5n"));
    assert_close(last(&outcome, "i(v1)"), -(1e-3 + 1e-3 + 2e-3), 1e-9);
}

/// A circuit without curves takes its steps with constant matrices.
#[test]
fn a_straight_model_with_a_constant_part_keeps_its_current_in_time() {
    let own = module("", "I(p, n) <+ 1m * V(p, n) + 5m + ddt(1p * V(p, n) + 3p);");
    let deck = format!("{OWN}V1 b 0 2\nR1 b a 1k\n.tran 1n 5n");
    let outcome = run_one(&own, &deck);
    // (2 V - v) / 1 kohm = (1 mS + 1 mS) v + 5 mA
    assert_close(last(&outcome, "v(a)"), -1.0, 1e-9);
    let own = module("", "I(p, n) <+ 5m * (1 + $abstime / 1n);");
    assert_close(last(&run_one(&own, &deck), "v(a)"), (2.0 - 30.0) / 2.0, 1e-9);
}

#[test]
fn terminals_may_be_left_open() {
    let own = "`include \"disciplines.vams\"\nmodule own(a, b, t);\ninout a, b, t;\n\
               electrical a, b, t;\nanalog begin\nI(a, b) <+ V(a, b) / 1k;\n\
               if ($port_connected(t)) I(t, b) <+ V(t, b) / 1k; else V(t, b) <+ 0;\nend\nendmodule\n";
    let deck = ".hdl own.va\n.model m own\nN1 a 0 m\nN2 a 0 a m\nV1 a 0 1\n.op";
    assert_close(last(&run_one(own, deck), "i(v1)"), -3e-3, 1e-9);
    let found = problems(own, ".hdl own.va\n.model m own\nN1 a 0 a a m\nV1 a 0 1\n.op");
    assert!(found[0].contains("3 terminals, but 4 nodes are given"), "{found:?}");
}

/// A sweep of the netlist and one of a script change parameters of models. Where nodes
/// come and go, only the netlist can do that.
/// BSIM-SOI has an option that makes another terminal the temperature.
#[test]
fn an_open_terminal_that_an_option_leaves_alone_stays_at_zero() {
    let own = module(
        "electrical t; parameter integer uses = 1;",
        "if (uses) I(t) <+ V(t) - V(p, n) * V(p, n);",
    );
    for (uses, expected) in [(1, 4.0), (0, 0.0)] {
        let deck = format!("{OWN}+ uses={uses}\nV1 a 0 2\n.tran 1n 5n");
        assert_close(last(&run_one(&own, &deck), "v(n1#t)"), expected, 1e-9);
    }
}

#[test]
fn parameters_can_be_swept_and_altered() {
    let deck = ".hdl parts.va\n.param ohms=1\n.model dm va_diode rs={ohms}\nI1 0 a 10m\n\
                N1 a 0 dm\n.step param ohms list 0 1 2\n.op";
    let points = run("", deck);
    let volts: Vec<f64> = points.iter().map(|point| last(&point.analyses[0], "v(a)")).collect();
    assert_close(volts[1] - volts[0], 10e-3, 1e-6);
    assert_close(volts[2] - volts[0], 20e-3, 1e-6);
}

#[test]
fn mistakes_have_a_place_in_the_model() {
    let deck = format!("{OWN}V1 a 0 1\n.op");
    let found = problems(&module("", "I(p, n) <+ nothing;"), &deck);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].ends_with("own.va:9:12") && found[0].contains("`nothing`"), "{found:?}");
    // What only the parameters of a device decide is found when it is built.
    let own = module("parameter integer mode = 0;", "if (mode == 1) $error(\"no mode %d\", mode);");
    assert_eq!(problems(&own, &deck), [""; 0]);
    let found = problems(&own, &deck.replace("m own", "m own mode=1"));
    assert!(found[0].contains("no mode") && found[0].contains("own.va:9:"), "{found:?}");
    assert_eq!(problems("", ".hdl nothing.va\nR1 a 0 1\n.op")[0].split(' ').next(), Some("E0401"));
}

#[test]
fn macros_can_be_defined_in_the_netlist() {
    let own = module("", "`ifdef FAST I(p, n) <+ `FAST * V(p, n); `endif");
    let own = own.replace("`ifdef FAST ", "\n`ifdef FAST\n").replace(" `endif", "\n`endif\n");
    let current = |options: &str| {
        let deck = format!(".hdl own.va {options}\n.model m own\nN1 a 0 m\nV1 a 0 1\n.op");
        -last(&run_one(&own, &deck), "i(v1)")
    };
    assert_close(current(""), 1e-3, 1e-9);
    assert_close(current("define=FAST=2m"), 3e-3, 1e-9);
    let found = problems(&own, ".hdl own.va fast\nR1 a 0 1\n.op");
    assert!(found[0].starts_with("E0405") && found[0].contains("define=name"), "{found:?}");
}

#[test]
fn a_model_that_needs_a_memory_gets_a_warning() {
    let own = "`include \"disciplines.vams\"
module own(a);
    inout a;
    electrical a;
    integer n, m, twice;
    real scratch;
    analog begin
        @(initial_step) begin
            m = 0;
            scratch = 2;
            twice = scratch;
        end
        n = n + 1;
        m = m + 1;
        scratch = twice * V(a);
        @(final_step) $strobe(\"%g\", scratch);
        I(a) <+ scratch * n;
    end
endmodule";
    let found = problems(own, ".hdl own.va\n.model m own\nV1 a 0 1\nN1 a m\n.op");
    let own = own.replace("n = n + 1", "n = 1 + 0 * $limit(V(a), \"mylim\", 1)");
    let more = problems(&own, ".hdl own.va\n.model m own\nV1 a 0 1\nN1 a m\n.op");
    let limit = "VA101 `$limit` knows no method `mylim`, so nothing is limited own.va:13:34";
    assert_eq!(more[0], limit);
    let expected = [
        "VA101 `n` does not keep its value from one evaluation to the next own.va:13:13",
        "VA101 `final_step` never comes, so this has no effect own.va:16:11",
    ];
    assert_eq!(found, expected);
}

/// Functions that call each other, each with the call inside so many parentheses.
fn nested_functions(functions: usize, parentheses: usize) -> String {
    let (open, close) = ("(1 + ".repeat(parentheses), ")".repeat(parentheses));
    let function = |index: usize| {
        let inner = if index == 0 { "x".to_owned() } else { format!("f{}(x)", index - 1) };
        format!(
            "analog function real f{index}; input x; real x; f{index} = {open}{inner}{close}; endfunction\n"
        )
    };
    let all: String = (0..functions).map(function).collect();
    format!(
        "`include \"disciplines.vams\"\nmodule deep(a, c); inout a, c; electrical a, c;\n{all}\
         analog I(a, c) <+ f{}(V(a, c)) * 1m;\nendmodule\n",
        functions - 1
    )
}

/// Each function keeps the limits for one expression, but all together could need more stack than there is.
#[test]
fn functions_inside_each_other_are_refused_or_fit_the_stack() {
    const DECK: &str = ".hdl \"own.va\"\n.model m deep\nV1 a 0 1\nN1 a 0 m\n.op";
    let try_both = || {
        let outcome = run(&nested_functions(20, 15), DECK).remove(0);
        // Each pair of parentheses adds 1 V, and the source has 1 V.
        let table = &outcome.analyses[0].tables[0];
        let current = table.columns.last().unwrap()[0];
        assert!((current + 0.301).abs() < 1e-12, "{current}");
        problems(&nested_functions(60, 100), DECK)
    };
    let worker = std::thread::Builder::new().stack_size(ohmic_session::STACK_BYTES);
    let found = worker.spawn(try_both).unwrap().join().unwrap();
    assert!(found.len() == 1 && found[0].contains("lie more than 700 deep"), "{found:?}");
}
