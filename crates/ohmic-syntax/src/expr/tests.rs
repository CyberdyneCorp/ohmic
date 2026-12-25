use std::collections::HashMap;

use ohmic_base::SourceId;
use proptest::prelude::*;

use super::*;

fn parse(text: &str) -> Result<Expr, Diagnostic> {
    Expr::parse(text, Span::new(SourceId(0), 0, text.len() as u32))
}

fn value(text: &str) -> f64 {
    let names = HashMap::from([("a", 7.0), ("b", 2.0), ("x_1", 0.5)]);
    parse(text).unwrap().eval(|name| names.get(name).copied()).unwrap()
}

fn code(text: &str) -> &'static str {
    match parse(text) {
        Err(error) => error.code,
        Ok(expr) => expr.eval(|_| None).unwrap_err().code,
    }
}

/// Every node and element is an input, in the order of first use.
#[derive(Default)]
struct Probes {
    inputs: Vec<String>,
    functions: HashMap<String, Arc<Function>>,
}

impl Probes {
    fn input(&mut self, name: String) -> Symbol {
        let index = self.inputs.iter().position(|input| *input == name).unwrap_or_else(|| {
            self.inputs.push(name);
            self.inputs.len() - 1
        });
        Symbol::Input(index)
    }

    fn define(&mut self, name: &str, arguments: &[&str], body: &str) {
        let function = Function {
            name: name.to_owned(),
            arguments: arguments.iter().map(|&argument| argument.to_owned()).collect(),
            body: parse(body).unwrap(),
            span: Span::new(SourceId(0), 0, 0),
        };
        self.functions.insert(name.to_owned(), Arc::new(function));
    }
}

impl Environment for Probes {
    fn name(&mut self, name: &str) -> Option<Symbol> {
        match name {
            "time" => Some(Symbol::Time),
            "temper" => Some(Symbol::Temperature),
            _ => None,
        }
    }

    fn function(&mut self, name: &str) -> Option<Arc<Function>> {
        self.functions.get(name).cloned()
    }

    fn voltage(&mut self, node: &str, _span: Span) -> Result<Symbol, Diagnostic> {
        if node == "0" {
            return Ok(Symbol::Constant(0.0));
        }
        Ok(self.input(format!("v({node})")))
    }

    fn current(&mut self, element: &str, _span: Span) -> Result<Symbol, Diagnostic> {
        Ok(self.input(format!("i({element})")))
    }
}

fn run(text: &str, inputs: &[f64]) -> (f64, Vec<f64>) {
    let program = parse(text).unwrap().compile(&mut Probes::default()).unwrap();
    let mut derivatives = vec![f64::NAN; inputs.len()];
    let inputs = Inputs { values: inputs, time: 0.0, temperature: 27.0 };
    let value = program.eval_with_derivatives(&inputs, &mut derivatives);
    assert_eq!(value.to_bits(), program.eval(&inputs).to_bits());
    (value, derivatives)
}

#[test]
fn precedence_matches_ngspice() {
    // Confirmed with ngspice: -4, 64, 0.5, 3.5, -49, 7 in B sources.
    assert_eq!(value("-2^2"), -4.0);
    assert_eq!(value("2^3^2"), 64.0);
    assert_eq!(value("2^-1"), 0.5);
    assert_eq!(value("a*2^-1"), 3.5);
    assert_eq!(value("-a**2"), -49.0);
    assert_eq!(value("1+2*3"), 7.0);
}

#[test]
fn operators() {
    for (text, expected) in [
        ("10-4-3", 3.0),
        ("12/4/3", 1.0),
        ("7%4*2", 6.0),
        ("-7%4", -3.0),
        ("1+2 < 4", 1.0),
        ("3 >= 4", 0.0),
        ("1 == 1 && 2 != 2", 0.0),
        ("0 && 0 || 1", 1.0),
        ("1 <> 2", 1.0),
        ("!a == 0", 1.0),
        ("- - 3", 3.0),
        ("2^3*2", 16.0),
        ("a > b ? 10 : 20", 10.0),
        ("0 ? 1 : 0 ? 2 : 3", 3.0),
        ("{a} * 'b+1' * (1)", 21.0),
        ("A + X_1", 7.5),
        ("1k + 1meg", 1_001_000.0),
        ("1e-3k", 1.0),
        ("2.5u", 2.5e-6),
        ("10µ", 10e-6),
        ("(-2)^3", -8.0),
    ] {
        assert_eq!(value(text), expected, "{text}");
    }
}

#[test]
fn functions() {
    for (text, expected) in [
        ("sqrt(16)", 4.0),
        ("log(e)", 1.0),
        ("ln(e)", 1.0),
        ("log10(1000)", 3.0),
        ("sin(pi/2)", 1.0),
        ("atan2(1, 1)", std::f64::consts::FRAC_PI_4),
        ("min(3, 2) + max(3, 2)", 5.0),
        ("pwr(-2, 2)", -4.0),
        ("pow(-2, 3)", -8.0),
        ("sgn(-3) + sgn(0)", -1.0),
        ("u(0) + u(1) + u(-1)", 1.5),
        ("u2(0.25) + u2(9)", 1.25),
        ("uramp(-1) + uramp(3)", 3.0),
        ("int(-2.7)", -2.0),
        ("nint(2.5) + nint(3.5)", 6.0),
        ("floor(-0.5) + ceil(0.5)", 0.0),
        ("limit(5, 0, 3)", 3.0),
        ("if(0, 1, 2)", 2.0),
        ("table(5, 0, 1, 2, 3)", 3.0),
        ("table(1, 0, 1, 2, 3)", 2.0),
        // `pwl` extends the last line, as ngspice does.
        ("pwl(5, 0, 1, 2, 3)", 6.0),
        ("sqr(3)", 9.0),
    ] {
        assert!((value(text) - expected).abs() < 1e-14, "{text}");
    }
}

#[test]
fn errors_have_codes_and_places() {
    for (text, expected) in [
        ("", "E0201"),
        ("1 +", "E0201"),
        ("1 2", "E0201"),
        ("(1", "E0201"),
        ("1)", "E0201"),
        ("a ? 1", "E0201"),
        ("v()", "E0201"),
        ("1 & 2", "E0201"),
        ("1k5", "E0202"),
        ("1..2", "E0202"),
        ("nope", "E0203"),
        ("time", "E0203"),
        ("f(1)", "E0204"),
        ("sin(1, 2)", "E0205"),
        ("table(1, 2)", "E0205"),
        ("table(1, 2, 3, 2, 4)", "E0205"),
        ("1/0", "E0206"),
        ("sqrt(-1)", "E0206"),
        ("ln(0)", "E0206"),
        ("exp(1000)", "E0206"),
        ("(-8)^0.5", "E0206"),
        ("v(a)", "E0208"),
        ("ddt(1)", "E0209"),
    ] {
        assert_eq!(code(text), expected, "{text}");
    }
    let error = parse("a + &").unwrap_err();
    assert_eq!((error.span.start, error.span.end), (4, 5), "{error}");
}

#[test]
fn faults_in_a_branch_not_taken_do_not_count() {
    assert_eq!(value("a == 7 ? 1 : 1/0"), 1.0);
    assert_eq!(code("1 ? 1/0 : 2"), "E0206");
    // A name that does not exist is a mistake in any branch.
    assert_eq!(code("1 ? 2 : nope"), "E0203");
}

#[test]
fn deep_nesting_is_an_error_and_long_sums_are_fine() {
    let deep = format!("{}1{}", "(".repeat(100_000), ")".repeat(100_000));
    assert_eq!(parse(&deep).unwrap_err().code, "E0207");
    assert_eq!(parse(&"-".repeat(100_000)).unwrap_err().code, "E0207");
    let long = vec!["1"; 100_000].join("+");
    assert_eq!(value(&long), 100_000.0);
}

#[test]
fn user_functions() {
    let mut scope = Probes::default();
    scope.define("sq", &["x"], "x*x");
    scope.define("hyp", &["a", "b"], "sqrt(sq(a) + sq(b))");
    scope.define("loop", &["x"], "loop(x)");
    scope.define("max", &["x"], "x + 1");
    scope.define("probe", &["x"], "v(x)");
    let eval = |text: &str, scope: &mut Probes| parse(text).unwrap().eval_in(scope);
    assert_eq!(eval("hyp(3, 4)", &mut scope).unwrap(), 5.0);
    assert_eq!(eval("max(1)", &mut scope).unwrap(), 2.0);
    for (text, expected) in
        [("sq(1, 2)", "E0205"), ("loop(1)", "E0207"), ("probe(1)", "E0205"), ("v(1)", "E0208")]
    {
        assert_eq!(eval(text, &mut scope).unwrap_err().code, expected, "{text}");
    }
    // Each function doubles the work, so this would never finish without a limit.
    scope.define("f0", &["x"], "x");
    for level in 1..60 {
        let previous = level - 1;
        let body = format!("f{previous}(x) + f{previous}(x)");
        scope.define(&format!("f{level}"), &["x"], &body);
    }
    assert_eq!(eval("f59(1)", &mut scope).unwrap_err().code, "E0207");
}

#[test]
fn time_temperature_and_repeated_probes() {
    let program = parse("time + temper*v(a) + v(a, b)*i(V1) + v(0)")
        .unwrap()
        .compile(&mut Probes::default())
        .unwrap();
    assert!(program.uses_time() && program.uses_temperature());
    assert_eq!(program.constant(), None);
    let mut slopes = [0.0; 3];
    let inputs = Inputs { values: &[2.0, 5.0, 10.0], time: 1.0, temperature: 27.0 };
    assert_eq!(program.eval_with_derivatives(&inputs, &mut slopes), 1.0 + 54.0 - 30.0);
    assert_eq!(slopes, [37.0, -10.0, -3.0]);
}

#[test]
fn a_branch_not_taken_cannot_poison_derivatives() {
    let (value, slopes) = run("v(a) > 0 ? ln(v(a)) : 2*v(a)", &[-3.0]);
    assert_eq!((value, slopes), (-6.0, vec![2.0]));
    let (value, slopes) = run("v(a) > 0 ? sqrt(v(a)) : 0", &[0.0]);
    assert_eq!((value, slopes), (0.0, vec![0.0]));
}

#[test]
fn outside_the_domain_is_nan_while_simulating() {
    assert!(run("sqrt(v(a))", &[-1.0]).0.is_nan());
    assert!(run("max(ln(v(a)), 0)", &[-1.0]).0.is_nan());
    assert!(run("uramp(sqrt(v(a)))", &[-1.0]).0.is_nan());
}

#[test]
fn tables_give_the_slope_of_their_segment() {
    let text = "table(v(a), -1, 0, 0, 1, 2, 5)";
    for (x, expected) in
        [(-9.0, (0.0, 0.0)), (-0.5, (0.5, 1.0)), (1.0, (3.0, 2.0)), (9.0, (5.0, 0.0))]
    {
        let (value, slopes) = run(text, &[x]);
        assert_eq!((value, slopes[0]), expected, "{x}");
    }
}

#[test]
fn combining_keeps_the_operands_apart() {
    let span = Span::new(SourceId(0), 0, 0);
    let square = Expr::voltage("a", "0", span)
        .combine(Combine::Multiply, &Expr::voltage("a", "0", span))
        .combine(Combine::Multiply, &Expr::number(3.0, span));
    let sum = Expr::current("v1", span).combine(Combine::Add, &square);
    let program = sum.compile(&mut Probes::default()).unwrap();
    let inputs = Inputs { values: &[5.0, 2.0], ..Inputs::default() };
    assert_eq!(program.eval(&inputs), 17.0);
    assert!(sum.has_probes());
}

#[test]
fn positions_inside_joined_text_are_not_invented() {
    let joined = Span::new(SourceId(3), 10, 50);
    assert_eq!(Expr::parse("1 + ?", joined).unwrap_err().span, joined);
}

/// Smooth expressions of `v(a)` and `v(b)`, whose values stay moderate.
fn smooth() -> impl Strategy<Value = String> {
    let leaf = prop_oneof![
        Just("v(a)".to_owned()),
        Just("v(b)".to_owned()),
        Just("v(a,b)".to_owned()),
        (1..30_i32).prop_map(|n| format!("{}", f64::from(n) / 10.0)),
    ];
    leaf.prop_recursive(4, 24, 3, |inner| {
        let unary = prop_oneof![
            Just("sin"),
            Just("cos"),
            Just("tanh"),
            Just("atan"),
            Just("asinh"),
            Just("-"),
        ];
        let positive =
            prop_oneof![Just("sqrt"), Just("ln"), Just("log10"), Just("acosh"), Just("abs")];
        let bounded = prop_oneof![
            Just("asin"),
            Just("acos"),
            Just("atanh"),
            Just("tan"),
            Just("exp"),
            Just("sinh"),
            Just("cosh")
        ];
        prop_oneof![
            (unary, inner.clone()).prop_map(|(f, x)| format!("{f}({x})")),
            (positive, inner.clone()).prop_map(|(f, x)| format!("{f}(2 + sqr({x}))")),
            (bounded, inner.clone()).prop_map(|(f, x)| format!("{f}(0.9*sin({x}))")),
            (inner.clone(), "[-+*]", inner.clone())
                .prop_map(|(x, o, y)| format!("({x}) {o} ({y})")),
            (inner.clone(), inner.clone()).prop_map(|(x, y)| format!("({x}) / (2 + cos({y}))")),
            (inner.clone(), inner.clone()).prop_map(|(x, y)| format!("(2 + sin({x}))^sin({y})")),
            (inner.clone(), inner.clone())
                .prop_map(|(x, y)| format!("pwr(-2 - sin({x}), sin({y}))")),
            (inner.clone(), inner).prop_map(|(x, y)| format!("atan2(3 + sin({x}), sin({y}))")),
        ]
    })
}

proptest! {
    #[test]
    fn derivatives_match_differences(text in smooth(), a in -2.0..2.0, b in -2.0..2.0) {
        // Fix the order of the inputs.
        let text = format!("0*v(a) + 0*v(b) + {text}");
        let (value, slopes) = run(&text, &[a, b]);
        prop_assume!(value.abs() < 1e3 && slopes.iter().all(|slope| slope.abs() < 1e3));
        for index in 0..2 {
            // Richardson extrapolation cancels the h² error of a central difference.
            let difference = |h: f64| {
                let mut at = [[a, b]; 2];
                at[0][index] += h;
                at[1][index] -= h;
                (run(&text, &at[0]).0 - run(&text, &at[1]).0) / (2.0 * h)
            };
            let (coarse, fine) = (difference(2e-4), difference(1e-4));
            // Skip points where differences themselves are not accurate.
            prop_assume!((coarse - fine).abs() < 1e-5);
            let expected = (4.0 * fine - coarse) / 3.0;
            let error = (slopes[index] - expected).abs();
            prop_assert!(error < 1e-6 * (1.0 + value.abs() + expected.abs()), "{} {} {}", text, slopes[index], expected);
        }
    }

    #[test]
    fn any_text_gives_an_expression_or_an_error(text in "[-+*/%^!<>=&|?:(),{}'\"a-ei-iv-v0-9.µ \t]{0,40}") {
        if let Ok(expr) = parse(&text) {
            let _ = expr.compile(&mut Probes::default());
        }
    }
}
