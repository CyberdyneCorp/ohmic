//! Checks that nothing of a model gets lost: every construct in the text, after the
//! preprocessor, must be in the form as many times.
//!
//! With `OHMIC_VERILOGA_MODELS` set to a folder, the test also compiles all models
//! in it. Such models are published by others and are not part of this repository.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::form::{Binary, Event, Expr, ExprKind, Math, Module, Stmt, StmtKind, Unary};
use crate::names::{Names, keyword};
use crate::preprocess::Preprocessor;
use crate::token::{Lexeme, Sign, Token};
use crate::{IncludedFile, Options, SourceFiles, Sources, compile};

type Counts = BTreeMap<&'static str, usize>;

/// Files next to the one that includes them.
#[derive(Debug)]
pub(crate) struct Folder;

impl SourceFiles for Folder {
    fn read(&self, path: &str, from: &str) -> Result<Option<IncludedFile>, String> {
        let path = Path::new(from).with_file_name(path);
        Ok(read(&path).map(|text| IncludedFile { name: path.display().to_string(), text }))
    }
}

pub(crate) fn read(path: &Path) -> Option<String> {
    std::fs::read(path).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// Operators that mean the same wherever they stand, and their operation.
const OPERATORS: &[(&str, Sign, Binary)] = &[
    ("+", Sign::Plus, Binary::Add),
    ("-", Sign::Minus, Binary::Subtract),
    ("==", Sign::Equal, Binary::Equal),
    ("*", Sign::Star, Binary::Multiply),
    ("/", Sign::Slash, Binary::Divide),
    ("%", Sign::Percent, Binary::Remainder),
    ("&&", Sign::AndAnd, Binary::And),
    ("||", Sign::OrOr, Binary::Or),
    ("<", Sign::Less, Binary::Less),
    ("<=", Sign::LessEqual, Binary::LessEqual),
    (">", Sign::Greater, Binary::Greater),
    (">=", Sign::GreaterEqual, Binary::GreaterEqual),
    ("&", Sign::And, Binary::BitAnd),
    ("|", Sign::Or, Binary::BitOr),
    ("^", Sign::Xor, Binary::BitXor),
    ("~^", Sign::Xnor, Binary::BitXnor),
    (">>", Sign::ShiftRight, Binary::ShiftRight),
    (">>>", Sign::ShiftRightSigned, Binary::ShiftRightSigned),
];

const MATH: &[(&str, Math)] = &[
    ("abs", Math::Absolute),
    ("exp", Math::Exponential),
    ("limexp", Math::LimitedExponential),
    ("ln", Math::Logarithm),
    ("log", Math::Logarithm10),
    ("sqrt", Math::SquareRoot),
    ("floor", Math::Floor),
    ("ceil", Math::Ceiling),
    ("cos", Math::Cosine),
    ("tan", Math::Tangent),
    ("asin", Math::ArcSine),
    ("acos", Math::ArcCosine),
    ("atan", Math::ArcTangent),
    ("sinh", Math::HyperbolicSine),
    ("cosh", Math::HyperbolicCosine),
    ("tanh", Math::HyperbolicTangent),
    ("asinh", Math::AreaSine),
    ("acosh", Math::AreaCosine),
    ("atanh", Math::AreaTangent),
];

/// Words that are counted under their own name.
const WORDS: &[&str] = &[
    "if",
    "case",
    "repeat",
    "ddt",
    "ddx",
    "min",
    "max",
    "pow",
    "atan2",
    "hypot",
    "analysis",
    "$limit",
    "$simparam",
    "$simparam$str",
    "$param_given",
    "$port_connected",
    "$temperature",
    "$vt",
    "$abstime",
    "$finish",
    "$stop",
    "$bound_step",
    "$discontinuity",
    "transition",
    "slew",
    "absdelay",
    "last_crossing",
    "cross",
    "above",
    "timer",
];

/// The parts of the text that belong to modules, without attributes.
fn relevant(tokens: &[Lexeme]) -> Vec<Token> {
    let mut found = Vec::new();
    let (mut is_module, mut is_attribute) = (false, false);
    for lexeme in tokens {
        match lexeme.token {
            Token::Word(keyword::MODULE) => is_module = true,
            Token::Word(keyword::ENDMODULE) => is_module = false,
            Token::Sign(Sign::OpenAttribute) => is_attribute = true,
            Token::Sign(Sign::CloseAttribute) => is_attribute = false,
            token if is_module && !is_attribute => found.push(token),
            _ => {}
        }
    }
    found
}

/// Whether a sign is no operator between two values: `I(<port>)` or `-x`.
fn is_other_use(token: Token, last: Option<Token>, next: Option<Token>) -> bool {
    let is_value = |token| match token {
        Some(Token::Word(name)) => !Names::is_reserved(name),
        Some(Token::Sign(Sign::CloseParen | Sign::CloseBracket)) => true,
        Some(Token::Integer(_) | Token::Real(_) | Token::Text(_) | Token::System(_)) => true,
        _ => false,
    };
    match token {
        Token::Sign(Sign::Plus | Sign::Minus) => !is_value(last),
        Token::Sign(Sign::Less) => last == Some(Token::Sign(Sign::OpenParen)),
        Token::Sign(Sign::Greater) => next == Some(Token::Sign(Sign::CloseParen)),
        _ => false,
    }
}

fn count_text(tokens: &[Lexeme], names: &Names, module: &Module) -> Counts {
    let mut counts = Counts::new();
    let mut add = |name| *counts.entry(name).or_default() += 1;
    let functions: Vec<&str> = module.functions.iter().map(|known| known.name.as_str()).collect();
    let tokens = relevant(tokens);
    for (at, token) in tokens.iter().enumerate() {
        let (last, next) = (at.checked_sub(1).map(|at| tokens[at]), tokens.get(at + 1).copied());
        if is_other_use(*token, last, next) {
            continue;
        }
        let is_called = tokens.get(at + 1) == Some(&Token::Sign(Sign::OpenParen));
        let (Token::Word(name) | Token::System(name)) = token else {
            match token {
                Token::Sign(Sign::Contribute) => add("<+"),
                Token::Sign(Sign::Question) => add("?"),
                Token::Sign(Sign::At) => add("@"),
                Token::Sign(Sign::Assign) => add("="),
                Token::Sign(Sign::Power) => add("pow"),
                Token::Sign(Sign::Not) => add("!"),
                Token::Sign(Sign::Tilde) => add("~"),
                Token::Sign(Sign::ShiftLeft | Sign::ShiftLeftSigned) => add("<<"),
                Token::Sign(sign) => {
                    OPERATORS
                        .iter()
                        .filter(|(_, known, _)| known == sign)
                        .for_each(|(n, ..)| add(n));
                }
                _ => {}
            }
            continue;
        };
        let word = names.text(*name);
        if let Some(word) = WORDS.iter().find(|known| **known == word) {
            // `aliasparam m = $mfactor` and the like are declarations.
            add(word);
        }
        if let Some((word, _)) = MATH.iter().find(|(known, _)| *known == word && is_called) {
            add(word);
        }
        match word {
            "while" | "for" => add("loop"),
            "idt" | "idtmod" => add("idt"),
            "laplace_nd" | "laplace_np" | "laplace_zd" | "laplace_zp" => add("laplace"),
            _ if word.starts_with("$dist_") || word.starts_with("$rdist_") => add("random"),
            "$random" | "$arandom" => add("random"),
            "white_noise" | "flicker_noise" | "noise_table" | "noise_table_log" => add("noise"),
            "$strobe" | "$display" | "$write" | "$monitor" | "$debug" | "$info" | "$warning"
            | "$error" | "$fatal" => add("print"),
            "V" | "I" | "Temp" | "Pwr" | "Wr" | "potential" | "flow" if is_called => add("access"),
            _ if is_called && functions.contains(&word) => add("call"),
            _ => {}
        }
        if *name == keyword::ENDFUNCTION {
            add("function");
        }
    }
    counts
}

fn count_expr(expr: &Expr, add: &mut dyn FnMut(&'static str)) {
    match &expr.kind {
        ExprKind::Math(function, _) => {
            MATH.iter().filter(|(_, known)| known == function).for_each(|(name, _)| add(name));
        }
        ExprKind::Binary(operation, ..) => match operation {
            Binary::Power => add("pow"),
            Binary::Minimum => add("min"),
            Binary::Maximum => add("max"),
            Binary::ArcTangent => add("atan2"),
            Binary::Hypotenuse => add("hypot"),
            Binary::ShiftLeft => add("<<"),
            _ => {
                let known = OPERATORS.iter().filter(|(_, _, known)| known == operation);
                known.for_each(|(name, ..)| add(name));
            }
        },
        ExprKind::Unary(Unary::Not, _) => add("!"),
        ExprKind::Unary(Unary::Invert, _) => add("~"),
        ExprKind::Choose { .. } => add("?"),
        ExprKind::Call { .. } => add("call"),
        ExprKind::Potential(_) | ExprKind::Flow(_) | ExprKind::TerminalFlow(_) => add("access"),
        ExprKind::TimeDerivative { .. } => add("ddt"),
        ExprKind::TimeIntegral(_) => add("idt"),
        ExprKind::Laplace(_) => add("laplace"),
        ExprKind::Transition(_) => add("transition"),
        ExprKind::Slew { .. } => add("slew"),
        ExprKind::Delay { .. } => add("absdelay"),
        ExprKind::LastCrossing { .. } => add("last_crossing"),
        ExprKind::PartialDerivative { .. } => {
            add("ddx");
            add("access");
        }
        ExprKind::Noise(_) => add("noise"),
        ExprKind::Random(_) => add("random"),
        ExprKind::Limit { .. } => add("$limit"),
        ExprKind::Analysis(_) => add("analysis"),
        ExprKind::SimulatorValue { .. } if expr.value_type == crate::form::Type::Text => {
            add("$simparam$str");
        }
        ExprKind::SimulatorValue { .. } => add("$simparam"),
        ExprKind::IsGiven(_) => add("$param_given"),
        ExprKind::IsConnected(_) => add("$port_connected"),
        ExprKind::Temperature => add("$temperature"),
        ExprKind::ThermalVoltage(_) => add("$vt"),
        ExprKind::Time => add("$abstime"),
        _ => {}
    }
}

fn count_stmt(stmt: &Stmt, add: &mut dyn FnMut(&'static str)) {
    match &stmt.kind {
        StmtKind::Assign(..) => add("="),
        StmtKind::Contribute { .. } => {
            add("<+");
            add("access");
        }
        StmtKind::Constrain { .. } => {
            add("access");
            add("==");
        }
        StmtKind::If(..) => add("if"),
        StmtKind::Case { .. } => add("case"),
        StmtKind::Loop { .. } => add("loop"),
        StmtKind::Repeat(..) => add("repeat"),
        StmtKind::At(events, _) => {
            add("@");
            for event in events {
                match event {
                    Event::InitialStep(_) | Event::FinalStep(_) => {}
                    Event::Cross { .. } => add("cross"),
                    Event::Above { .. } => add("above"),
                    Event::Timer { .. } => add("timer"),
                    Event::Change(_) => add("a change of"),
                    Event::Moved { .. } => add("absdelta"),
                }
            }
        }
        StmtKind::Print(..) => add("print"),
        StmtKind::Finish { is_stop, .. } => add(if *is_stop { "$stop" } else { "$finish" }),
        StmtKind::BoundStep(_) => add("$bound_step"),
        StmtKind::Discontinuity(_) => add("$discontinuity"),
    }
}

/// Counts what the statements and declarations of a module lead to, so that an
/// expression that nothing uses is missing here.
fn count_form(module: &Module) -> Counts {
    let mut counts = Counts::new();
    let mut add = |name| *counts.entry(name).or_default() += 1;
    let mut roots = Vec::new();
    let functions = module.functions.iter().flat_map(|function| &function.body);
    for stmt in functions.chain(&module.initial).chain(&module.analog) {
        stmt.walk(&mut |stmt| {
            count_stmt(stmt, &mut add);
            stmt.for_each_expr(&mut |id| roots.push(id));
        });
    }
    for source in &module.noise {
        source.for_each_operand(&mut |id| roots.push(id));
    }
    for parameter in &module.parameters {
        add("=");
        parameter.aliases.iter().for_each(|_| add("="));
        roots.extend(&parameter.defaults);
        for allowed in &parameter.allowed {
            match &allowed.set {
                crate::form::AllowedSet::Values(values) => roots.extend(values),
                crate::form::AllowedSet::Interval { low, high } => {
                    roots.extend([low, high].into_iter().flatten().map(|bound| bound.value));
                }
            }
        }
    }
    module.multiplier_aliases.iter().for_each(|_| add("="));
    module.functions.iter().for_each(|_| add("function"));
    // The hidden seeds of random numbers have a value that nobody assigns in the text.
    let is_written = |variable: &&crate::form::Variable| {
        !variable.initial.is_empty() && !variable.name.starts_with("the seed of")
    };
    for variable in module.variables.iter().filter(is_written) {
        add("=");
        roots.extend(&variable.initial);
    }
    while let Some(id) = roots.pop() {
        let expr = module.expr(id);
        count_expr(expr, &mut add);
        expr.kind.for_each_operand(&mut |operand| roots.push(operand));
    }
    counts
}

/// Compares text and form of one file, and returns how much was compared.
fn compare(path: &Path, options: &Options) -> usize {
    let text = read(path).unwrap();
    let name = path.display().to_string();
    let library = compile(&name, &text, &Folder, options).unwrap_or_else(|why| panic!("{why}"));
    let (mut names, mut sources, mut warnings) = (Names::new(), Sources::default(), Vec::new());
    let tokens = Preprocessor::new(&Folder, options, &mut names, &mut sources, &mut warnings)
        .run(&name, &text, &options.defines)
        .unwrap();
    let [module] = &library.modules[..] else { panic!("{name} has not one module") };
    let text = count_text(&tokens, &names, module);
    let form = count_form(module);
    assert_eq!(text, form, "{name}");
    text.values().sum()
}

#[test]
fn the_form_has_everything_that_the_text_has() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/models/everything.va");
    assert!(compare(&path, &Options::default()) > 150);
}

/// Models in the folder and below that contain a module themselves.
pub(crate) fn models(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            models(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "va")
            && read(&path)
                .is_some_and(|text| text.contains("endmodule") || text.contains("_module"))
        {
            found.push(path);
        }
    }
}

#[test]
fn published_models_are_complete() {
    let Some(folder) = std::env::var_os("OHMIC_VERILOGA_MODELS") else {
        eprintln!("skipped: OHMIC_VERILOGA_MODELS names no folder with models");
        return;
    };
    let mut found = Vec::new();
    models(Path::new(&folder), &mut found);
    assert!(!found.is_empty());
    for path in found {
        for defines in [vec![], vec![("__NGSPICE__".to_owned(), "1".to_owned())]] {
            let options = Options { defines, ..Options::default() };
            let compared = compare(&path, &options);
            eprintln!("{}: {compared} constructs", path.display());
        }
    }
}
