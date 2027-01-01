//! Reading whole decks into trees.

#![allow(clippy::panic, reason = "the helpers of these tests fail by panicking")]

use ohmic_base::{SourceId, Span};
use ohmic_syntax::{
    Arg, Definition, Dialect, Element, Node, Statement, Tree, Value, parse_blocks, split_cards,
};
use proptest::prelude::*;

fn read(text: &str) -> Tree {
    let cards = split_cards(SourceId(0), text, false, Dialect::Ngspice);
    assert!(cards.diagnostics.is_empty(), "{:?}", cards.diagnostics);
    parse_blocks(&cards.cards)
}

fn clean(text: &str) -> Vec<Node> {
    let tree = read(text);
    assert!(tree.diagnostics.is_empty(), "{:?}", tree.diagnostics);
    tree.nodes
}

/// The only diagnostic for `text`, with the text it points at.
fn problem(text: &str) -> (&'static str, &str) {
    let tree = read(text);
    let [diagnostic] = &tree.diagnostics[..] else { panic!("{text}: {:?}", tree.diagnostics) };
    (diagnostic.code, at(text, diagnostic.span))
}

fn at(text: &str, span: Span) -> &str {
    &text[span.start as usize..span.end as usize]
}

fn element(text: &str) -> Element {
    match clean(text).pop() {
        Some(Node::Statement(Statement::Element(element))) => Element::clone(&element),
        other => panic!("{other:?}"),
    }
}

/// A compact picture of arguments, with expressions shown by value.
fn show(args: &[Arg]) -> String {
    let value = |value: &Value| match value {
        Value::Word(word) => word.text.clone(),
        Value::Text(text, _) => format!("{text:?}"),
        Value::Expr(expr) => match expr.eval(|_| Some(2.0)) {
            Ok(number) => format!("<{number}>"),
            Err(_) => "<expr>".to_owned(),
        },
    };
    let show_one = |arg: &Arg| match arg {
        Arg::Value(one) => value(one),
        Arg::Group(group) => {
            let name = group.name.as_ref().map_or("", |word| &word.text);
            format!("{name}[{}]", show(&group.args))
        }
        Arg::Assign(key, values) => {
            let inside: Vec<_> = key.arguments.iter().map(|word| word.text.as_str()).collect();
            let values: Vec<_> = values.iter().map(value).collect();
            let inside =
                if inside.is_empty() { String::new() } else { format!("[{}]", inside.join(" ")) };
            format!("{}{inside}={}", key.name.text, values.join(","))
        }
        Arg::Output(_, text) => format!("<{text}>"),
    };
    args.iter().map(show_one).collect::<Vec<_>>().join(" ")
}

#[test]
fn element_arguments() {
    for (text, expected) in [
        ("R1 In OUT 1K", "in out 1k"),
        ("r1 net-1 a+b 'x*3' tc = 1 , 2 m={x}", "net-1 a+b <6> tc=1,2 m=<2>"),
        ("V1 a 0 DC 1 AC 1 90 PULSE(0 {x} 1n)", "a 0 dc 1 ac 1 90 pulse[0 <2> 1n]"),
        ("V1 a 0 pulse (0, 5)", "a 0 pulse [0 5]"),
        ("E1 a b (c,d) 5", "a b [c d] 5"),
        ("E1 a 0 POLY(2) c 0 d 0 0 1 1", "a 0 poly[2] c 0 d 0 0 1 1"),
        ("E1 a 0 VALUE = {x*2}", "a 0 value=<4>"),
        ("G1 a 0 cur='x*2' m=3", "a 0 cur=<4> m=3"),
        ("E1 a 0 TABLE {x} = (0, 1) (2, 3)", "a 0 table <2> [0 1] [2 3]"),
        ("B1 a 0 V = 1 + x * 2 tc1=5", "a 0 v=<5> tc1=5"),
        ("B1 a 0 i=v(a, 0) - {x}", "a 0 i=<expr>"),
        ("M1 d g s b nch w=2*x l=1e-6", "d g s b nch w=<4> l=1e-6"),
        ("X1 a b sub PARAMS:w=1 l=2", "a b sub params: w=1 l=2"),
        ("Q1 (c b e) mod ic=(1,2)", "[c b e] mod ic=1,2"),
        ("D1 a 0 d is=1, n=2", "a 0 d is=1 n=2"),
        ("W1 a 0 data=(2, (0 5 -1), (1meg 7, 1)) n=2", "a 0 data=2,0,5,-1,1meg,7,1 n=2"),
        ("R1 a 0 file=\"My File\"", "a 0 file=\"My File\""),
    ] {
        assert_eq!(show(&element(text).args), expected, "{text}");
    }
}

#[test]
fn an_expression_can_span_lines() {
    let text = "B1 a 0 v = 1 +\n* note\n+ 2 * nope(\n+ 3)";
    let Element { args, .. } = element(text);
    let Some(Arg::Assign(_, values)) = args.last() else { panic!("{args:?}") };
    let Value::Expr(expr) = &values[0] else { panic!("{values:?}") };
    let error = expr.eval(|_| None).unwrap_err();
    assert_eq!(at(text, error.span), "nope");
}

#[test]
fn commands_keep_their_text() {
    let nodes = clean(
        ".MEAS tran Rise trig v(a) val={x*2} rise=1\n.save v(Out) @m1[gm]\n.ic v(a)=1, v(b)=2",
    );
    let commands: Vec<_> = nodes
        .iter()
        .map(|node| match node {
            Node::Statement(Statement::Command(command)) => {
                (command.name.text.as_str(), command.text.as_str(), show(&command.args))
            }
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(commands[0], ("meas", "tran Rise trig v(a) val={x*2} rise=1", String::new()));
    assert_eq!(commands[1], ("save", "v(Out) @m1[gm]", "v[out] @m1[gm]".to_owned()));
    assert_eq!(commands[2].2, "v[a]=1 v[b]=2");
}

/// The analysis or the frequency in front is never an operand.
#[test]
fn the_first_output_can_start_with_a_sign() {
    for (text, expected) in [
        (".print dc -i(v1) v(b)", "dc <-i(v1)> v[b]"),
        (".print dc - i(v1)", "dc <- i(v1)>"),
        (".plot dc +v(b)", "dc <+v(b)>"),
        (".plot tran, -v(a)", "tran <-v(a)>"),
        (".four 1k -v(b)", "1k <-v(b)>"),
        (".four {2*f} -v(b)", "<4> <-v(b)>"),
        (".save -i(v1)", "<-i(v1)>"),
        (".save v(a) -v(b)", "<v(a) -v(b)>"),
    ] {
        match clean(text).pop() {
            Some(Node::Statement(Statement::Command(command))) => {
                assert_eq!(show(&command.args), expected, "{text}");
            }
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn outputs_can_be_expressions() {
    for (text, expected) in [
        ("tran v(a) V(a,b), vdb(a) v1#branch in", "tran v[a] v[a b] vdb[a] v1#branch in"),
        ("tran V(g)/10 v(a) - v(b) i(v1)*2", "tran <v(g)/10> <v(a) - v(b)> <i(v1)*2>"),
        ("tran par('v(a)*3') {V(a)+k} '2*v(b)' 2*v(b)", "tran <v(a)*3> <v(a)+k> <2*v(b)> <2*v(b)>"),
        (
            "tran (v(a)+v(b))/2 abs(v(a)) i(v1),-v(a)",
            "tran <(v(a)+v(b))/2> <abs(v(a))> i[v1] <-v(a)>",
        ),
        ("tran v(a) (0,5)", "tran v[a] [0 5]"),
        ("@m1[gm] db(v(a)) all", "@m1[gm] db[v[a]] all"),
    ] {
        for name in ["print", "save", "four"] {
            match clean(&format!(".{name} {text}")).pop() {
                Some(Node::Statement(Statement::Command(command))) => {
                    assert_eq!(show(&command.args), expected, "{text}");
                }
                other => panic!("{other:?}"),
            }
        }
    }
}

#[test]
fn definitions() {
    let nodes = clean(".param a = 1 + 2 b='a*2', c={a} f(x)='x*x'\n.func g(x, y) {x*y}");
    let names: Vec<_> = nodes
        .iter()
        .flat_map(|node| match node {
            Node::Statement(Statement::Define(definitions)) => definitions,
            other => panic!("{other:?}"),
        })
        .map(|definition| match definition {
            Definition::Parameter(name, _) => name.text.clone(),
            Definition::Function(function) => {
                format!("{}/{}", function.name, function.arguments.join("/"))
            }
        })
        .collect();
    assert_eq!(names, ["a", "b", "c", "f/x", "g/x/y"]);
    // Files in CDL begin with a `.PARAM` that defines nothing.
    let empty = clean(".PARAM\n.param a=1");
    assert!(matches!(&empty[0], Node::Statement(Statement::Define(none)) if none.is_empty()));
}

#[test]
fn malformed_statements_point_at_the_mistake() {
    for (text, expected) in [
        ("R1 a 0 {1+2", ("E0103", "{")),
        ("R1 a 0 '1+2", ("E0103", "'")),
        ("V1 a 0 pulse(0 1", ("W0104", "(")),
        ("V1 a 0 pulse 0 1)", ("W0104", ")")),
        ("V1 a 0 pulse 0 1) ac 1", ("E0104", ")")),
        ("R1 a{i} 0 1", ("E0105", "{")),
        ("R1 a 0 {i}k", ("E0105", "k")),
        ("R1 a {1} = 5", ("E0106", "=")),
        ("R1 a 0 r=", ("E0106", "=")),
        (".param a", ("E0106", "a")),
        (".csparam", ("E0107", "m")),
        (".param a={1+}", ("E0201", "}")),
        (".param a={1 2}", ("E0201", "2")),
        (".param a=1k5", ("E0202", "1k5")),
        (".func f(x,x) {x}", ("E0107", "x")),
        (".func f {x}", ("E0107", "{")),
        ("(1)", ("E0107", "(")),
    ] {
        assert_eq!(problem(text), expected, "{text}");
    }
}

#[test]
fn blocks_nest() {
    let nodes = clean(
        ".SUBCKT Amp In (Out) params: gain=1 bw='2*3'\n.if (gain > 1)\nR1 in out 1\n\
         .elseif gain\n.else\nR2 in out 2\n.endif\n.subckt inner a\n.ends inner\n.ends amp\n\
         .subckt bare\n.eom",
    );
    let [Node::Subcircuit(amp), Node::Subcircuit(bare)] = &nodes[..] else { panic!("{nodes:?}") };
    let ports: Vec<_> = amp.ports.iter().map(|port| port.text.as_str()).collect();
    assert_eq!((amp.name.text.as_str(), ports), ("amp", vec!["in", "out"]));
    assert_eq!(amp.params.iter().map(|(name, _)| &name.text).collect::<Vec<_>>(), ["gain", "bw"]);
    let [Node::If(condition), Node::Subcircuit(_)] = &amp.body[..] else { panic!("{amp:?}") };
    let shape: Vec<_> =
        condition.branches.iter().map(|(test, body)| (test.is_some(), body.len())).collect();
    assert_eq!(shape, [(true, 1), (true, 0), (false, 1)]);
    assert!(bare.ports.is_empty());
}

#[test]
fn a_single_equals_sign_compares_in_conditions_only() {
    let same = |a: &str, b: &str| {
        let test = |text: &str| {
            let nodes = clean(&format!(".if {text}\n.endif"));
            let [Node::If(block)] = &nodes[..] else { panic!("{nodes:?}") };
            let condition = block.branches[0].0.clone().unwrap();
            let values = |name: &str| (name == "a").then_some(2.0);
            condition.eval(values).unwrap()
        };
        assert_eq!(test(a), test(b), "{a}");
    };
    same("(a = 2)", "(a == 2)");
    same("a = 3", "a == 3");
    same("a >= 2 && a = 2", "1");
    assert_eq!(problem(".param b={a = 2}").0, "E0201");
}

#[test]
fn unmatched_blocks() {
    for (text, expected) in [
        (".subckt a b\nR1 b 0 1", "E0301"),
        (".if 1\nR1 b 0 1", "E0301"),
        (".subckt a b\n.if 1\n.ends", "E0301"),
        (".ends", "E0302"),
        (".endif", "E0302"),
        (".else", "E0302"),
        (".if 1\n.else\n.else\n.endif", "E0302"),
        (".subckt a b\n.ends c", "W0301"),
        (".subckt a b b\n.ends", "E0107"),
        (".if (1 2)\n.endif", "E0201"),
        (".if 1\n.endif 5", "E0107"),
    ] {
        assert_eq!(problem(text).0, expected, "{text}");
    }
}

/// Definitions are lost with an error, but not with a remark.
#[test]
fn a_warning_loses_no_definition() {
    assert!(!read(".subckt a b\n.ends c").lost_definition);
    assert!(read(".param b").lost_definition);
}

#[test]
fn runaway_nesting_is_one_error_per_block() {
    let text = format!("{}{}", ".if 1\n".repeat(70), ".endif\n".repeat(70));
    let tree = read(&text);
    assert_eq!(tree.diagnostics.len(), 6);
    assert!(tree.diagnostics.iter().all(|diagnostic| diagnostic.code == "E0303"));
}

#[test]
fn every_mistake_is_reported() {
    let tree = read("R1 a 0 {\nR2 a 0 1\n.param b\nR3 a 0 (");
    // The parenthesis without an end is a warning, so its element is kept.
    assert_eq!((tree.diagnostics.len(), tree.nodes.len()), (3, 2));
}

proptest! {
    #[test]
    fn any_text_is_read_without_panic(
        text in "(\\.subckt|\\.ends|\\.if|\\.endif|\\.param|\\.func|\\.control|\\.end|[-a-dvx0-9 =(){}\\\\,'\"*+$;/.µ\r\n\t]){0,80}",
        dialect in proptest::sample::select(&Dialect::ALL[..]),
    ) {
        let cards = split_cards(SourceId(0), &text, true, dialect);
        let tree = parse_blocks(&cards.cards);
        for diagnostic in cards.diagnostics.iter().chain(&tree.diagnostics) {
            prop_assert!(diagnostic.span.start <= diagnostic.span.end);
            // Slicing panics if a span splits a character.
            let _ = at(&text, diagnostic.span);
        }
    }
}

fn tree_as(dialect: Dialect, text: &str) -> Tree {
    parse_blocks(&split_cards(SourceId(0), text, false, dialect).cards)
}

#[test]
fn hspice_quotes_expressions_twice() {
    let text = "R1 a 0 \"2*x\"\n.param y=\"1+2\"\n.include \"a b\"\n";
    let tree = tree_as(Dialect::Hspice, text);
    assert!(tree.diagnostics.is_empty(), "{:?}", tree.diagnostics);
    let [Node::Statement(Statement::Element(r1)), _, Node::Statement(Statement::Command(include))] =
        &tree.nodes[..]
    else {
        panic!("{:?}", tree.nodes);
    };
    assert!(matches!(r1.args[2], Arg::Value(Value::Expr(_))));
    assert!(matches!(&include.args[0], Arg::Value(Value::Text(name, _)) if name == "a b"));
    assert!(matches!(
        &tree_as(Dialect::Ngspice, text).nodes[0],
        Node::Statement(Statement::Element(r1)) if matches!(r1.args[2], Arg::Value(Value::Text(..)))
    ));
}

#[test]
fn pspice_parameters_need_no_equals_sign() {
    let text = ".PARAM ptemp 27 rval {2*ptemp}\n";
    assert!(tree_as(Dialect::Pspice, text).diagnostics.is_empty());
    assert_eq!(tree_as(Dialect::Ngspice, text).diagnostics.len(), 1);
}

#[test]
fn ports_of_pspice_can_be_optional() {
    let text = ".subckt nand a b OPTIONAL: DPWR=$G_DPWR, DGND = $G_DGND PARAMS: x=1\n.ends\n";
    let tree = tree_as(Dialect::Pspice, text);
    assert!(tree.diagnostics.is_empty(), "{:?}", tree.diagnostics);
    let [Node::Subcircuit(nand)] = &tree.nodes[..] else { panic!("{:?}", tree.nodes) };
    assert_eq!(nand.ports.iter().map(|port| &port.text).collect::<Vec<_>>(), ["a", "b"]);
    let optional: Vec<_> =
        nand.optional.iter().map(|(port, node)| (port.text.as_str(), node.text.as_str())).collect();
    assert_eq!(optional, [("dpwr", "$g_dpwr"), ("dgnd", "$g_dgnd")]);
    assert_eq!(nand.params.len(), 1);

    let codes = |header: &str| -> Vec<_> {
        let tree = tree_as(Dialect::Pspice, &format!(".subckt s {header}\n.ends\n"));
        tree.diagnostics.iter().map(|problem| problem.code).collect()
    };
    let malformed = codes("a a");
    assert_eq!(malformed.len(), 1);
    assert_eq!(codes("a optional: a=b"), malformed);
    assert_eq!(codes("a optional: b=c b=d"), malformed);
    assert_eq!(codes("a optional: b"), malformed);
    assert_eq!(codes("a text: file=\"x\""), ["E0304"]);
}
