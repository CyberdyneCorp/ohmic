//! `.option rcfreq`: which resistors and capacitors go, and which stay.

use super::*;

/// A line of ten pieces from `a` to `b`, with nodes `n1` to `n9`.
fn line() -> String {
    let node = |index: usize| match index {
        0 => "a".to_owned(),
        10 => "b".to_owned(),
        index => format!("n{index}"),
    };
    let piece = |index: usize| {
        let (from, to) = (node(index), node(index + 1));
        format!("R{index} {from} {to} 10\nC{index} {to} 0 1f\n")
    };
    format!("V1 a 0 1\nM1 0 b 0 0 n\n.model n nmos\n{}", (0..10).map(piece).collect::<String>())
}

fn nodes(compiled: &Compiled) -> Vec<&str> {
    let mut names: Vec<_> = compiled.elaborator.nodes.keys().map(String::as_str).collect();
    names.sort_unstable();
    names
}

fn outcome(compiled: &Compiled) -> crate::Reduction {
    compiled.elaborator.shrink.outcome.unwrap()
}

#[test]
fn inner_nodes_go_and_others_stay() {
    let all = clean(&line());
    assert_eq!(all.elaborator.nodes.len(), 11);
    assert!(all.elaborator.shrink.outcome.is_none());
    let less = clean(&format!("{}.option rcfreq=1g", line()));
    assert_eq!(nodes(&less), ["a", "b"]);
    let found = outcome(&less);
    assert_eq!((found.before, found.after, found.nodes), (20, 3, 9));
    assert!(found.error > 0.0 && found.error <= 0.05);
    // By hand: ten times 10 Ohm, and the Elmore delay 10 Ohm * 1 fF * (1 + ... + 10).
    let value = |name: &str| match less.spec(name).kind {
        ohmic_device::ElementKind::Resistor { value: Some(value) }
        | ohmic_device::ElementKind::Capacitor { value: Some(value) } => value,
        ref other => panic!("{other:?}"),
    };
    let names: Vec<&str> = less.elaborator.drafts.iter().map(|draft| &*draft.spec.name).collect();
    let end =
        names.iter().find(|name| name.starts_with('c') && less.terminals(name).contains(&"b"));
    let ohms = names.iter().find(|name| name.starts_with("r#")).unwrap();
    assert!((value(ohms) - 100.0).abs() < 1e-9);
    assert!((value(end.unwrap()) * 100.0 / 550e-15 - 1.0).abs() < 1e-9);
}

/// Statements, expressions, scripts, models and options can need a node or an element.
#[test]
fn what_is_named_stays() {
    let with = |more: &str| {
        let compiled = compile(&format!("{}.option rcfreq=1g\n{more}", line()));
        assert!(!compiled.elaborator.scopes.reports.has_errors(), "{more}");
        nodes(&compiled).join(" ")
    };
    assert_eq!(with(".tran 1n 1n\n.print tran v(n4)"), "a b n4");
    assert_eq!(with(".tran 1n 1n\n.meas tran x find V(N5) at=1n"), "a b n5");
    assert_eq!(with(".ic v(n6)=1"), "a b n6");
    assert_eq!(with("B1 0 b i=v(n7)*1u"), "a b n7");
    assert_eq!(with(".func f(x)={v(x)}\nB1 0 b i=f(n7)*1u"), "a b n7");
    assert_eq!(with("E1 q 0 n3 0 2\nR99 q 0 1"), "a b n3 q");
    assert_eq!(with("D1 n2 0 d\n.model d d"), "a b n2");
    // Both nodes of an element, which keeps its name.
    assert_eq!(with(".tran 1n 1n\n.print tran i(r4)"), "a b n4 n5");
    assert_eq!(with("R77 n1 n8 1k tc1=1m"), "a b n1 n8");
    assert_eq!(with("R77 n1 n8 r\n.model r r r=1k"), "a b n1 n8");
}

#[test]
fn nodes_in_scripts_stay() {
    let text = format!("{}.option rcfreq=1g\n.control\nrun\nplot v(n4)\n.endc\n.op", line());
    assert_eq!(nodes(&compile(&text)), ["a", "b", "n4"]);
}

#[test]
fn nodes_inside_subcircuits_go_too() {
    let text = "V1 a 0 1\nX1 a b s\nM1 0 b 0 0 n\n.model n nmos\n.subckt s p q\nR1 p m 10\n\
                R2 m q 10\nC1 m 0 1f\nC2 m 0 0\n.ends\n.option rcfreq=1g";
    let compiled = clean(text);
    assert_eq!(nodes(&compiled), ["a", "b"]);
    let named = compile(&format!("{text}\n.tran 1n 1n\n.print tran v(x1.m)"));
    assert_eq!(nodes(&named), ["a", "b", "x1.m"]);
}

#[test]
fn a_tight_error_leaves_everything_as_it_is() {
    let compiled = clean(&format!("{}.option rcfreq=100g rcerror=1e-9", line()));
    let found = outcome(&compiled);
    assert_eq!((found.before, found.after, found.nodes, found.error), (20, 20, 0, 0.0));
    assert_eq!(compiled.ohms("r3"), 10.0);
}

#[test]
fn the_options_are_checked() {
    let found = |options: &str| problems(&format!("{}{options}", line()));
    assert_eq!(found(".option rcfreq=-1"), [(code::BAD_VALUE, "-1".to_owned())]);
    assert!(clean(&format!("{}.option rcfreq=0", line())).elaborator.shrink.outcome.is_none());
    assert_eq!(found(".option rcfreq=1g rcerror=2"), [(code::BAD_VALUE, "2".to_owned())]);
    assert_eq!(found(".option rcerror=0.1")[0].0, code::OPTION_IGNORED);
    let probe = format!("{}.option rcfreq=1g\n.tran 1n 1n\n.probe alli", line());
    let compiled = compile(&probe);
    assert!(compiled.problems().iter().any(|found| found.0 == code::OPTION_IGNORED));
    assert_eq!(compiled.elaborator.nodes.len(), 11);
    // Two of the same name are still a mistake.
    assert_eq!(found(".option rcfreq=1g\nR1 a b 5")[0].0, code::DUPLICATE_ELEMENT);
}

/// A sensitivity and `savecurrents` have a result for each element, and shunts go to each node.
#[test]
fn some_statements_need_every_element_and_node() {
    let sensitivity = ".tran 1n 1n\n.sens v(b)";
    let script = ".control\nSENS v(b)\n.endc\n.op";
    let currents = ".option savecurrents";
    for more in [sensitivity, script, currents, ".option cshunt=1f", ".option rshunt=1g"] {
        let compiled = compile(&format!("{}.option rcfreq=1g rcerror=0.1\n{more}", line()));
        let ignored = |found: &&Diagnostic| found.code == code::OPTION_IGNORED;
        assert_eq!(compiled.diagnostics.iter().filter(ignored).count(), 1, "{more}");
        assert_eq!(compiled.elaborator.nodes.len(), 11, "{more}");
    }
}

#[test]
fn a_named_node_with_an_empty_capacitor_stays() {
    let text = format!("{}C99 z 0 0\n.option rcfreq=1g\n.tran 1n 1n\n.print tran v(z)", line());
    let compiled = compile(&text);
    assert_eq!(nodes(&compiled), ["a", "b", "z"]);
    let found: Vec<_> = compiled.problems().into_iter().map(|found| found.0).collect();
    assert_eq!(found, [code::UNUSED_NODE]);
}
