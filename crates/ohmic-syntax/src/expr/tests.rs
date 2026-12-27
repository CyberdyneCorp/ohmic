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

    fn has_probe(&self, _: Probe, name: &str) -> bool {
        name == "taken"
    }
}

fn run(text: &str, inputs: &[f64]) -> (f64, Vec<f64>) {
    let program = parse(text).unwrap().compile(&mut Probes::default()).unwrap();
    let mut derivatives = vec![f64::NAN; inputs.len()];
    let inputs = Inputs { values: inputs, time: 0.0, temperature: 27.0, frequency: 0.0 };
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
        ("idt(1)", "E0209"),
        ("ddt(1, 2)", "E0205"),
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
    for (text, expected) in [("sq(1, 2)", "E0205"), ("loop(1)", "E0207"), ("v(1)", "E0208")] {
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

/// The inputs that an expression reads after `functions` are inserted.
fn inputs_of(text: &str, functions: &[(&str, &[&str], &str)]) -> Result<Vec<String>, Diagnostic> {
    let mut scope = Probes::default();
    for (name, arguments, body) in functions {
        scope.define(name, arguments, body);
    }
    parse(text)?.compile(&mut scope).map(|_| scope.inputs)
}

#[test]
fn an_argument_can_name_a_node_or_an_element() {
    let functions: &[(&str, &[&str], &str)] = &[
        ("volts", &["n"], "v(n)"),
        ("twice", &["m"], "2*volts(m)"),
        ("across", &["p", "q"], "v(p, q)"),
        ("amps", &["x"], "i(x)"),
        ("mixed", &["taken"], "v(taken) + taken"),
        ("unused", &["x"], "1"),
    ];
    let inputs = |text| inputs_of(text, functions).unwrap();
    assert_eq!(inputs("volts(out)"), ["v(out)"]);
    assert_eq!(inputs("twice(Out)"), ["v(out)"]);
    assert_eq!(inputs("across(a, 7)"), ["v(a)", "v(7)"]);
    assert_eq!(inputs("amps(vs)"), ["i(vs)"]);
    // A value is no name while there is a node with the name of the argument.
    assert_eq!(inputs("mixed(17)"), ["v(taken)"]);
    // Only plain digits can be the name of a node.
    assert_eq!(inputs("volts(1k)"), ["v(n)"]);
    for (text, expected) in
        [("mixed(out)", "E0203"), ("unused(out)", "E0203"), ("volts(out) + out", "E0203")]
    {
        assert_eq!(inputs_of(text, functions).unwrap_err().code, expected, "{text}");
    }
}

/// An environment of constants with random numbers.
struct Lottery(ohmic_base::Random);

impl Environment for Lottery {
    fn name(&mut self, _: &str) -> Option<Symbol> {
        None
    }

    fn function(&mut self, _: &str) -> Option<Arc<Function>> {
        None
    }

    fn random(&mut self) -> Option<&mut ohmic_base::Random> {
        Some(&mut self.0)
    }
}

#[test]
fn random_functions_have_their_mean_and_spread() {
    // Mean, standard deviation and largest distance from the mean.
    let cases = [
        ("agauss(5, 3, 3)", 5.0, 1.0, f64::INFINITY),
        ("gauss(5, 0.3, 3)", 5.0, 0.5, f64::INFINITY),
        ("aunif(5, 3)", 5.0, 3.0 / 3.0_f64.sqrt(), 3.0),
        ("unif(5, 0.2)", 5.0, 1.0 / 3.0_f64.sqrt(), 1.0),
        ("limit(5, 3)", 5.0, 3.0, 3.0),
    ];
    for (text, mean, deviation, reach) in cases {
        let expr = parse(text).unwrap();
        assert!(expr.draws());
        let mut lottery = Lottery(ohmic_base::Random::new(1));
        let values: Vec<f64> = (0..20_000).map(|_| expr.eval_in(&mut lottery).unwrap()).collect();
        let count = values.len() as f64;
        let average = values.iter().sum::<f64>() / count;
        let variance = values.iter().map(|x| (x - average).powi(2)).sum::<f64>() / count;
        // Five standard errors.
        assert!((average - mean).abs() < 5.0 * deviation / count.sqrt(), "{text}: {average}");
        assert!((variance.sqrt() / deviation - 1.0).abs() < 0.03, "{text}: {variance}");
        assert!(values.iter().all(|x| (x - mean).abs() <= reach + 1e-12), "{text}");
    }
    assert!(!parse("limit(5, 3, 7)").unwrap().draws());
}

#[test]
fn random_functions_check_their_arguments() {
    let mut lottery = Lottery(ohmic_base::Random::new(1));
    for (text, expected) in
        [("agauss(1, 2)", "E0205"), ("agauss(1, 2, -1)", "E0205"), ("unif(1, 1/0)", "E0206")]
    {
        let error = parse(text).unwrap().eval_in(&mut lottery).unwrap_err();
        assert_eq!(error.code, expected, "{text}");
    }
    assert_eq!(code("agauss(1, 2, 3)"), "E0209");
}

#[test]
fn a_sigma_of_zero_means_no_spread() {
    let mut lottery = Lottery(ohmic_base::Random::new(1));
    for text in ["agauss(5, 3, 0)", "gauss(5, 3, 1 > 2 ? 1 : 0)"] {
        assert_eq!(parse(text).unwrap().eval_in(&mut lottery).unwrap(), 5.0, "{text}");
    }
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
    let inputs = Inputs { values: &[2.0, 5.0, 10.0], time: 1.0, temperature: 27.0, frequency: 0.0 };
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
    fn any_text_gives_an_expression_or_an_error(text in "[-+*/%^!~<>=&|?:(),{}'\"a-ei-iv-v0-9.µ \t]{0,40}", dialect in proptest::sample::select(&Dialect::ALL[..])) {
        if let Ok(expr) = Expr::parse_as(dialect, &text, Span::new(SourceId(0), 0, text.len() as u32)) {
            let _ = expr.compile(&mut Probes::default());
        }
    }
}

mod dialects {
    use super::*;
    use Dialect::{Hspice, Ltspice, Ngspice, Pspice};

    fn parse_as(dialect: Dialect, text: &str) -> Result<Expr, Diagnostic> {
        Expr::parse_as(dialect, text, Span::new(SourceId(0), 0, text.len() as u32))
    }

    /// The value of a constant, and that of the same text while simulating,
    /// where `x` is an input of zero.
    fn both(dialect: Dialect, text: &str) -> [f64; 2] {
        let mut probes = Probes::default();
        let constant = parse_as(dialect, text).unwrap().eval(|_| None);
        let program = parse_as(dialect, &text.replace('(', "(v(x)+")).unwrap();
        let program = program.compile(&mut probes).unwrap();
        let values = vec![0.0; probes.inputs.len()];
        let inputs = Inputs { values: &values, ..Inputs::default() };
        [constant.unwrap(), program.eval(&inputs)]
    }

    #[test]
    fn functions_with_a_meaning_of_their_own() {
        let ln2 = std::f64::consts::LN_2;
        for (dialect, text, expected) in [
            (Ngspice, "pwr(-2, 2)", -4.0),
            (Hspice, "pwr(-2, 2)", -4.0),
            (Pspice, "pwr(-2, 2)", 4.0),
            (Ltspice, "pwr(-2, 2)", 4.0),
            (Pspice, "pwrs(-2, 2)", -4.0),
            (Ltspice, "pwrs(-2, 2)", -4.0),
            (Ltspice, "pow(-2, 3)", -8.0),
            (Ltspice, "pow(-2, 1.5)", 0.0),
            (Hspice, "pow(-2, 2.9)", 4.0),
            (Hspice, "sqrt(-4)", -2.0),
            (Ltspice, "sqrt(-4)", 0.0),
            (Hspice, "log(-2)", -ln2),
            (Hspice, "log10(-100)", -2.0),
            (Hspice, "db(-100)", -40.0),
            (Hspice, "sign(3, -5)", -3.0),
            (Hspice, "agauss(5, 1, 3) + gauss(5, 1, 3, 2)", 10.0),
            (Hspice, "aunif(5, 1) + unif(5, 1) + limit(5, 1)", 15.0),
            (Ltspice, "fabs(-3)", 3.0),
            (Ngspice, "limit(3, 5, 0)", 0.0),
            (Pspice, "limit(3, 5, 0)", 3.0),
            (Ltspice, "limit(7, 5, 0)", 5.0),
            (Pspice, "stp(0)", 0.0),
            (Pspice, "stp(1)", 1.0),
            (Pspice, "m(-3) + r(2) + img(5) + p(5)", 5.0),
            (Ngspice, "u(0)", 0.5),
            (Ltspice, "u(0)", 0.0),
            (Ltspice, "buf(0.5)", 0.0),
            (Ltspice, "buf(0.6)", 1.0),
            (Ltspice, "inv(0.4)", 1.0),
            (Ltspice, "round(-2.5)", -3.0),
            (Ltspice, "cbrt(-8)", -2.0),
            (Ltspice, "hypot(3, 4)", 5.0),
            (Ngspice, "if(0.3, 1, 2)", 1.0),
            (Ltspice, "if(0.3, 1, 2)", 2.0),
        ] {
            for value in both(dialect, text) {
                assert!((value - expected).abs() < 1e-12, "{dialect} {text}: {value}");
            }
        }
    }

    #[test]
    fn operators_with_a_meaning_of_their_own() {
        for (dialect, text, expected) in [
            (Ngspice, "(-2)^3", -8.0),
            (Hspice, "(-2)**3", -8.0),
            (Pspice, "(-2)**3", -8.0),
            (Ltspice, "(-2)**3", -8.0),
            (Pspice, "(1)^(1)", 0.0),
            (Ltspice, "(2)^(0)", 1.0),
            (Pspice, "(1) | (0) & (0)", 1.0),
            (Ltspice, "(1) | (0) & (0)", 0.0),
            (Pspice, "~(1) + (2)", 2.0),
            (Pspice, "~(1>2) & (3)", 1.0),
            (Ltspice, "!(0.3)", 1.0),
            (Ltspice, "(0.3) || (0.4)", 0.0),
            (Ltspice, "(0.3) ? 1 : 2", 2.0),
        ] {
            assert_eq!(both(dialect, text), [expected; 2], "{dialect} {text}");
        }
        assert_eq!(parse_as(Hspice, "\"1 + 2\"").unwrap().eval(|_| None), Ok(3.0));
        for text in ["1 & 2", "1 | 2", "~1"] {
            let error = parse_as(Ngspice, text).unwrap_err();
            assert!(error.help.is_some_and(|help| help.contains("dialect")), "{text}");
        }
    }

    #[test]
    fn powers_have_exact_derivatives() {
        for (dialect, text) in
            [(Pspice, "v(a) ** v(b)"), (Ltspice, "v(a) ** v(b)"), (Ltspice, "pow(v(a), v(b))")]
        {
            let mut probes = Probes::default();
            let program = parse_as(dialect, text).unwrap().compile(&mut probes).unwrap();
            for point in [[-1.7, 1.3], [-1.7, 2.0], [0.8, -0.6]] {
                let at = |values: &[f64]| program.eval(&Inputs { values, ..Inputs::default() });
                let mut slopes = [0.0; 2];
                let inputs = Inputs { values: &point, ..Inputs::default() };
                program.eval_with_derivatives(&inputs, &mut slopes);
                // The exponent 2 stands for a constant, by which nobody derives.
                let count = if point[1] == 2.0 { 1 } else { 2 };
                for index in 0..count {
                    let (mut low, mut high) = (point, point);
                    low[index] -= 1e-6;
                    high[index] += 1e-6;
                    let slope = (at(&high) - at(&low)) / 2e-6;
                    assert!((slopes[index] - slope).abs() < 1e-6, "{dialect} {text} {point:?}");
                }
            }
        }
    }

    #[test]
    fn names_of_the_temperature() {
        struct Warm;
        impl Environment for Warm {
            fn name(&mut self, name: &str) -> Option<Symbol> {
                (name == "temper").then_some(Symbol::Constant(27.0))
            }

            fn function(&mut self, _: &str) -> Option<Arc<Function>> {
                None
            }
        }
        let value = |dialect, text| parse_as(dialect, text).unwrap().eval_in(&mut Warm);
        assert_eq!(value(Pspice, "temp"), Ok(27.0));
        assert_eq!(value(Ltspice, "temp"), Ok(27.0));
        assert!((value(Pspice, "vt").unwrap() - 0.025_864_9).abs() < 1e-6);
        assert!(value(Ngspice, "temp").is_err() && value(Ltspice, "vt").is_err());
    }

    #[test]
    fn random_functions_of_ltspice() {
        struct Chance(ohmic_base::Random);
        impl Environment for Chance {
            fn name(&mut self, _: &str) -> Option<Symbol> {
                None
            }

            fn function(&mut self, _: &str) -> Option<Arc<Function>> {
                None
            }

            fn random(&mut self) -> Option<&mut ohmic_base::Random> {
                Some(&mut self.0)
            }
        }
        let mut chance = Chance(ohmic_base::Random::new(1));
        for (text, middle, reach) in [("mc(10, 0.1)", 10.0, 1.0), ("flat(2)", 0.0, 2.0)] {
            let expr = parse_as(Ltspice, text).unwrap();
            assert!(expr.draws());
            let values: Vec<f64> = (0..500).map(|_| expr.eval_in(&mut chance).unwrap()).collect();
            assert!(values.iter().all(|value| (value - middle).abs() <= reach), "{text}");
            assert!(values.iter().any(|value| value - middle > 0.9 * reach), "{text}");
            assert!(values.iter().any(|value| middle - value > 0.9 * reach), "{text}");
        }
        let gauss = parse_as(Ltspice, "gauss(3)").unwrap();
        let square: f64 = (0..2000).map(|_| gauss.eval_in(&mut chance).unwrap().powi(2)).sum();
        assert!((square / 2000.0 / 9.0 - 1.0).abs() < 0.15, "{square}");
        assert!(gauss.draws() && !parse_as(Ngspice, "mc(1, 1)").unwrap().draws());
    }
}
