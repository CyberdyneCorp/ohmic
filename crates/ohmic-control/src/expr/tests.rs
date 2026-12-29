//! Tests of the parser.

use super::parse::*;

/// The tree with every operation in parentheses.
fn show(expr: &Expr) -> String {
    match expr {
        Expr::Number(value) => value.to_string(),
        Expr::Name(name) => name.clone(),
        Expr::Call(name, arguments) => {
            let arguments: Vec<_> = arguments.iter().map(show).collect();
            format!("{name}<{}>", arguments.join(" "))
        }
        Expr::Negate(inner) => format!("(neg {})", show(inner)),
        Expr::Not(inner) => format!("(not {})", show(inner)),
        Expr::Binary(operator, a, b) => format!("({operator:?} {} {})", show(a), show(b)),
        Expr::Index(value, from, to) => {
            let to = to.as_ref().map(|to| format!(" {}", show(to))).unwrap_or_default();
            format!("{}[{}{to}]", show(value), show(from))
        }
        Expr::Between(value, from, _) => format!("{}[[{}]]", show(value), show(from)),
        Expr::Choose(a, b, c) => format!("(if {} {} {})", show(a), show(b), show(c)),
    }
}

fn parsed(text: &str) -> String {
    parse(text).map_or_else(|error| error, |expr| show(&expr))
}

#[test]
fn operators_bind_as_in_ngspice() {
    assert_eq!(parsed("-2^2"), "(neg (Power 2 2))");
    assert_eq!(parsed("2^3^-2"), "(Power 2 (Power 3 (neg 2)))");
    assert_eq!(parsed("10-3-2"), "(Subtract (Subtract 10 3) 2)");
    assert_eq!(parsed("~1+1"), "(not (Add 1 1))");
    assert_eq!(parsed("a>=1 & b<3 or c"), "(Or (And (GreaterEqual a 1) (Less b 3)) c)");
    assert_eq!(parsed("a ? 1 : b ? 2 : 3"), "(if a 1 (if b 2 3))");
    assert_eq!(parsed("(1, 2+1)"), "(Pair 1 (Add 2 1))");
    assert_eq!(parsed("not a = 0"), "(Equal (not a) 0)");
}

#[test]
fn names_and_indices() {
    assert_eq!(parsed("v(net-1, 3)"), "(Subtract v(net-1) v(3))");
    assert_eq!(parsed("tran1.v(out)[2]"), "tran1.v(out)[2]");
    assert_eq!(parsed("@m.x1.m1[gm]*2"), "(Multiply @m.x1.m1[gm] 2)");
    assert_eq!(parsed("a[1][0:2]"), "a[1][0 2]");
    assert_eq!(parsed("a[[1,2]]"), "a[[1]]");
    assert_eq!(parsed("v1#branch"), "v1#branch");
    assert_eq!(parsed("m1:g#branch*2"), "(Multiply m1:g#branch 2)");
    assert_eq!(parsed("i(m1, g)"), "i(m1:g)");
    assert_eq!(parsed("vd_m1:d:s"), "vd_m1:d:s");
    assert_eq!(parsed("a?b:c"), parsed("a ? b : c"));
    assert_eq!(parsed("a[b:c]"), "a[b c]");
    assert_eq!(parsed("max(x, mean(y))"), "max<x mean<y>>");
    assert_eq!(parsed("1.5meg+2volts+.5"), "(Add (Add 1500000 2) 0.5)");
    assert_eq!(parsed("order"), "order");
    assert_eq!(parsed("1e3k + 1k"), "(Add 1000 1000)");
    assert_eq!(parsed("vdb(3, a)"), "db<(Subtract v(3) v(a))>");
}

#[test]
fn several_expressions_share_a_line() {
    let texts = |text: &str| -> Vec<String> {
        parse_all(text).unwrap().into_iter().map(|parsed| parsed.text).collect()
    };
    assert_eq!(texts("a v(b, c)  d[1] mag(e) * 2"), ["a", "v(b, c)", "d[1]", "mag(e) * 2"]);
    assert_eq!(texts("pi -pi"), ["pi -pi"]);
    assert_eq!(texts("(a) (b)"), ["(a)", "(b)"]);
    assert!(texts("  ").is_empty());
}

#[test]
fn mistakes_are_explained() {
    assert_eq!(parsed("a +"), "the expression `a +` is not complete");
    assert_eq!(parsed("a b"), "unexpected `b` in `a b`");
    assert_eq!(parsed("(a"), "expected `)` at the end of `(a`");
    assert_eq!(parsed("a[1"), "expected `]` at the end of `a[1`");
    assert_eq!(parsed("{"), "unexpected `{` in `{`");
    assert!(parsed(&"(".repeat(1000)).contains("nests"));
    assert!(parsed(&"-".repeat(1000)).contains("nests"));
}
