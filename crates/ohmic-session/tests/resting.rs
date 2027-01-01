//! Circuits with many slow devices: these run on several threads, and rest while their voltages
//! hardly change.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_results::{MemorySink, Run, Silent, Table};
use ohmic_session::{LoadContext, NetlistFiles, Session};

/// The file `mos.va`.
#[derive(Debug)]
struct Transistor(String);

impl NetlistFiles for Transistor {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        let is_known = path == Path::new("mos.va");
        is_known.then(|| path.to_owned()).ok_or_else(|| Error::from(ErrorKind::NotFound))
    }

    fn read(&self, _identity: &Path) -> Result<Vec<u8>> {
        Ok(self.0.clone().into_bytes())
    }
}

/// A transistor in Verilog-A that calculates about as much as a published model: many parts of
/// a channel beside each other, each with a threshold of its own. `more` is added to the current.
fn transistor(more: &str) -> String {
    let mut parts = String::new();
    for part in 0..24 {
        let threshold = 0.3 + 0.004 * f64::from(part);
        parts += &format!(
            "vp = (V(g, b) - {threshold}) * sign / 1.2;\n\
             a = ln(1 + limexp((vp - V(s, b) * sign) / (2 * $vt)));\n\
             c = ln(1 + limexp((vp - V(d, b) * sign) / (2 * $vt)));\n\
             i = i + (a * a - c * c) * (1 + 0.1 * tanh(V(d, s)) * tanh(V(d, s)));\n\
             q = q + (a + c) / sqrt(1 + 0.1 * (a + c));\n"
        );
    }
    format!(
        "`include \"disciplines.vams\"\nmodule mos(d, g, s, b);\ninout d, g, s, b;\n\
         electrical d, g, s, b;\nparameter real sign = 1;\nparameter real w = 1u;\n\
         parameter real l = 0.1u;\nreal vp, a, c, i, q;\nanalog begin\ni = 0;\nq = 0;\n{parts}\
         I(d, s) <+ sign * 1e-7 * w / l * i {more};\n\
         I(g, s) <+ ddt(1e-5 * w * sign * 1e-3 * w * q + 1n * w * V(g, s));\n\
         end\nendmodule\n"
    )
}

/// The same chains with such transistors.
fn verilog_chains(count: usize, options: &str) -> String {
    let text = chains(count, "", options).replace("\nMp", "\nNp").replace("\nMn", "\nNn");
    text.replace(".model n nmos", ".hdl mos.va\n.model n mos sign=1")
        .replace(".model p pmos", ".model p mos sign=-1")
}

/// Chains of three inverters. A pulse runs through the first and the others rest.
fn chains(count: usize, card: &str, options: &str) -> String {
    let mut text = format!(
        "chains\n.options {options}\nVd vdd 0 1.2\nVl low 0 0\n\
         Vc clk 0 pulse(0 1.2 20p 20p 20p 80p 1n)\n.model n nmos {card}\n.model p pmos {card}\n"
    );
    for chain in 0..count {
        let mut from = if chain == 0 { "clk".to_owned() } else { "low".to_owned() };
        for stage in 0..3 {
            let to = format!("n{chain}_{stage}");
            let name = format!("{chain}_{stage}");
            text += &format!(
                "Mp{name} {to} {from} vdd vdd p w=1u l=0.1u\n\
                 Mn{name} {to} {from} 0 0 n w=0.5u l=0.1u\nC{name} {to} 0 1f\n"
            );
            from = to;
        }
    }
    text + ".tran 5p 0.2n\n.end\n"
}

fn solve(text: &str, threads: usize) -> Table {
    solve_with(&transistor(""), text, threads)
}

/// Solves with this file `mos.va`.
fn solve_with(transistor: &str, text: &str, threads: usize) -> Table {
    let files = Arc::new(Transistor(transistor.to_owned()));
    let context = LoadContext { files, ..LoadContext::default() };
    let (session, loaded) = Session::parse_in("test.cir".into(), text.to_owned(), &[], context);
    let mut session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let analysis = session.analyses()[0].clone();
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
    let sink = pool.install(|| {
        let mut sink = MemorySink::default();
        let cancel = CancelToken::default();
        let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
        session.run(&analysis, &mut run).map(|()| sink)
    });
    sink.unwrap().into_tables().remove(0)
}

/// The largest difference between two results at the same times.
fn distance(a: &Table, b: &Table) -> f64 {
    assert_eq!(a.columns[0], b.columns[0], "the steps are the same");
    let pairs = a.columns.iter().zip(&b.columns).flat_map(|(a, b)| a.iter().zip(b));
    pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f64::max)
}

#[test]
fn any_number_of_threads_gives_the_same_bits() {
    // Fewer than 200 transistors would stay on one thread.
    let mut texts: Vec<_> =
        [("level=54", "bypass=0"), ("level=54", "bypass=1"), ("level=68", "bypass=1")]
            .map(|(card, options)| chains(35, card, options))
            .into();
    texts.extend(["bypass=0", "bypass=1"].map(|options| verilog_chains(35, options)));
    for text in texts {
        let alone = solve(&text, 1);
        for threads in [2, 5] {
            let is_same = solve(&text, threads).columns == alone.columns;
            assert!(is_same, "{threads} threads: {text}");
        }
    }
}

/// What resting transistors leave out is far below the tolerance of 0.1 %, for every kind of
/// transistor that may rest.
#[test]
fn resting_changes_results_by_much_less_than_the_tolerance() {
    for card in ["level=54", "level=54 rgatemod=3 rbodymod=1 rdsmod=1", "level=49", "level=58"] {
        let [on, off] =
            ["bypass=1", "bypass=0"].map(|options| solve(&chains(12, card, options), 1));
        let distance = distance(&on, &off);
        assert!(distance > 0.0, "{card}: nothing has rested");
        assert!(distance < 1e-5, "{card}: {distance}");
    }
}

/// Neither the order of the transistors nor what they stand beside may change more than rounding
/// does, if they are evaluated side by side while others rest.
#[test]
fn transistors_in_verilog_rest() {
    let [on, off] = ["bypass=1", "bypass=0"].map(|options| solve(&verilog_chains(12, options), 1));
    let distance = distance(&on, &off);
    assert!(distance > 0.0, "nothing has rested");
    assert!(distance < 1e-5, "{distance}");
}

/// A current that depends on the time goes on while the voltages rest.
#[test]
fn a_transistor_that_follows_the_time_never_rests() {
    let transistor = transistor("+ 1u * sin(1e9 * $abstime)");
    let results = ["bypass=1", "bypass=0"]
        .map(|options| solve_with(&transistor, &verilog_chains(12, options), 1));
    assert!(results[0].columns == results[1].columns);
}

/// The guide promises it only for `.tran`: the search for a periodic state repeats the same steps.
#[test]
fn transistors_do_not_rest_in_a_periodic_state() {
    let results = ["bypass=1", "bypass=0"].map(|options| {
        let text = chains(12, "level=54", options);
        solve(&text.replace(".tran 5p 0.2n", ".pss 1g 0 n0_2 20 2"), 1)
    });
    assert!(results[0].columns == results[1].columns);
}

/// 60 transistors are evaluated each time, so that small circuits keep their results.
#[test]
fn small_circuits_have_no_resting_transistors() {
    let results =
        ["bypass=1", "bypass=0"].map(|options| solve(&chains(10, "level=54", options), 1));
    assert!(results[0].columns == results[1].columns);
}

/// The leakage of one more transistor is all that holds its source, behind a milliohm, so that
/// the solver needs twice the digits from the start. It then evaluates all transistors in every
/// iteration. What resting ones among them say does not fit to that: with 600 transistors of a
/// real chip, it took 45 % more iterations.
#[test]
fn no_transistor_rests_while_the_solver_needs_more_digits() {
    // With noise in the netlist, source and drain have nodes behind a milliohm.
    let more = "Vneg neg 0 -0.5\nMs vdd neg open 0 n w=1u l=0.1u\n.noise v(n0_2) Vc dec 1 1 1\n";
    let results = ["bypass=1", "bypass=0"].map(|options| {
        let text = chains(12, "level=54 tnoimod=1 rbodymod=1", options);
        solve(&text.replace(".end\n", &format!("{more}.end\n")), 1)
    });
    assert!(results[0].columns == results[1].columns);
}
