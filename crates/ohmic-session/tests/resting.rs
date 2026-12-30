//! Circuits with many slow devices: these run on several threads, and rest while their voltages
//! hardly change.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::PathBuf;

use ohmic_base::CancelToken;
use ohmic_results::{MemorySink, Run, Silent, Table};
use ohmic_session::Session;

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
    let (session, loaded) = Session::parse(PathBuf::from("test.cir"), text.to_owned(), &[]);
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
    for (card, options) in
        [("level=54", "bypass=0"), ("level=54", "bypass=1"), ("level=68", "bypass=1")]
    {
        let text = chains(35, card, options);
        let alone = solve(&text, 1);
        for threads in [2, 5] {
            let is_same = solve(&text, threads).columns == alone.columns;
            assert!(is_same, "{card} {options} {threads}");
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
