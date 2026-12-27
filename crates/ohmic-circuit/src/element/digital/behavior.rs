//! The sections of `LOGICEXP`, `PINDLY` and `CONSTRAINT` of `PSpice`.
//!
//! The parser has settled their grammar. Here names become inputs, outputs,
//! variables and functions, and expressions become lists of gates or conditions
//! that need only what comes before them.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use ohmic_base::Span;
use ohmic_event::{Behavior, Function, Level, Path, Phase, Rule, Shape, Side, Step, Test, Wire};
use ohmic_syntax::behavior::{Content, Delay, Enable, Formula, Join, Section, Term};
use ohmic_syntax::expr::Expr;
use ohmic_syntax::{Element, Value, Word};

use super::OPEN;
use crate::code;
use crate::elaborate::Elaborator;
use crate::scope::ScopeId;

mod limit;

/// So many gates and conditions, for each output that needs them all, count as
/// one more element.
const TERMS_PER_ELEMENT: usize = 64;

/// What a term of a condition is.
#[derive(Clone, Copy)]
enum Meaning {
    /// The place of a condition.
    Test(usize),
    /// Something with a level, which only a comparison can use.
    Side(Side),
}

/// A device whose sections are being read.
struct Compiler<'a> {
    elaborator: &'a mut Elaborator,
    scope: ScopeId,
    /// The names of the nodes as they are written.
    inputs: &'a [String],
    outputs: &'a [String],
    /// Which of the inputs are enables.
    enables: Range<usize>,
    behavior: Behavior,
    /// What `LOGIC:` has assigned so far.
    wires: HashMap<String, Wire>,
    /// The conditions that `BOOLEAN:` has assigned so far.
    variables: HashMap<String, usize>,
    /// For each condition, whether it depends on the change of an output.
    of_output: Vec<bool>,
    sources: Vec<Option<Wire>>,
    paths: Vec<Option<Path>>,
}

impl Elaborator {
    /// Reads the sections of a device with these nodes. The outer `None` means
    /// that an error was reported.
    #[allow(clippy::option_option, reason = "the outer level is an error that was reported")]
    pub(super) fn behavior(
        &mut self,
        scope: ScopeId,
        element: &Element,
        shape: &Shape,
        names: &[String],
    ) -> Option<Option<Arc<Behavior>>> {
        let Some(needed) = shape.section() else { return Some(None) };
        let (inputs, outputs) = names.split_at(shape.inputs());
        let mut compiler = Compiler {
            elaborator: self,
            scope,
            inputs,
            outputs,
            enables: shape.enables(),
            behavior: Behavior::default(),
            wires: HashMap::new(),
            variables: HashMap::new(),
            of_output: Vec::new(),
            sources: vec![None; outputs.len()],
            paths: vec![None; outputs.len()],
        };
        let allowed: &[&str] = if shape.timing().is_some() {
            &["logic"]
        } else if outputs.is_empty() {
            &["boolean", "setup_hold", "width", "freq", "general"]
        } else {
            &["boolean", "pindly", "tristate", "setup_hold", "width", "freq", "general"]
        };
        for section in &element.sections {
            let name = &section.name;
            if !allowed.contains(&name.text.as_str()) {
                let message = format!("this device has no section `{}:`", name.text);
                return compiler.error(code::UNKNOWN_PARAMETER, message, name.span);
            }
            compiler.section(section)?;
        }
        let is_empty = compiler.behavior.checks.is_empty() && outputs.is_empty();
        if element.sections.is_empty() || is_empty {
            let message = format!("this device needs a section `{needed}`");
            return compiler.error(code::INCOMPLETE_ELEMENT, message, element.span);
        }
        let behavior = compiler.finish(element.span, shape.timing().is_some())?;
        let tests = behavior.tests.len() * behavior.paths.len().max(1);
        self.states += (behavior.steps.len() + tests) / TERMS_PER_ELEMENT;
        Some(Some(Arc::new(behavior)))
    }
}

/// The constant that a word stands for where no node has this name.
fn constant(name: &str) -> Option<Level> {
    match name {
        "0" => Some(Level::Zero),
        "1" => Some(Level::One),
        "x" => Some(Level::Unknown),
        "r" => Some(Level::Rising),
        "f" => Some(Level::Falling),
        _ => None,
    }
}

fn function(join: Join) -> Function {
    match join {
        Join::And => Function::And,
        Join::Xor => Function::Xor,
        Join::Or => Function::Or,
    }
}

/// `trn_lh` and the like.
fn transition(name: &str) -> Option<Test> {
    let phase = |letter: char| match letter {
        'l' => Some(Some(Phase::Low)),
        'h' => Some(Some(Phase::High)),
        'z' => Some(Some(Phase::Off)),
        '$' => Some(None),
        _ => None,
    };
    let mut letters = name.strip_prefix("trn_")?.chars();
    let (from, to) = (phase(letters.next()?)?, phase(letters.next()?)?);
    (from != to && letters.next().is_none()).then_some(Test::Transition([from, to]))
}

impl Compiler<'_> {
    fn error<T>(
        &mut self,
        code: &'static str,
        message: impl Into<String>,
        span: Span,
    ) -> Option<T> {
        self.elaborator.scopes.error(code, message, span);
        None
    }

    fn section(&mut self, section: &Section) -> Option<()> {
        match &section.content {
            Content::Equations(equations) if section.name.text == "logic" => {
                equations.iter().try_for_each(|(name, formula)| self.assign(name, formula))
            }
            Content::Equations(equations) => {
                equations.iter().try_for_each(|(name, formula)| self.define(name, formula))
            }
            Content::Delays(enable, delays) => {
                let enable = match enable {
                    Some(enable) => Some(self.enable(enable)?),
                    None => None,
                };
                delays.iter().try_for_each(|(outputs, delay)| self.delay(enable, outputs, delay))
            }
            Content::Limit(limit) => self.limit(&section.name, limit),
        }
    }

    /// Puts the outputs in order once all sections are read.
    fn finish(mut self, span: Span, has_logic: bool) -> Option<Behavior> {
        for (index, name) in self.outputs.iter().enumerate() {
            let is_missing =
                if has_logic { self.sources[index].is_none() } else { self.paths[index].is_none() };
            if is_missing && name != OPEN {
                let message = format!("nothing is assigned to the output `{name}`");
                return self.error(code::INCOMPLETE_ELEMENT, message, span);
            }
        }
        if has_logic {
            let open = Wire::Level(Level::Unknown);
            let sources = self.sources.iter().map(|source| source.unwrap_or(open));
            self.behavior.sources = sources.collect();
        } else if !self.outputs.is_empty() {
            let open = Path { enable: None, rule: self.behavior.rules.len() };
            self.behavior.rules.push(Rule::Delay([None; 3]));
            self.behavior.paths = self.paths.iter().map(|path| path.unwrap_or(open)).collect();
        }
        Some(self.behavior)
    }

    /// The place of the first input called `name`.
    fn input(&self, name: &str) -> Option<usize> {
        self.inputs.iter().position(|input| input == name)
    }

    fn needed_input(&mut self, word: &Word) -> Option<usize> {
        self.input(&word.text).or_else(|| {
            let message = format!("`{}` is no input of this device", word.text);
            self.error(code::WRONG_PORTS, message, word.span)
        })
    }

    /// A number that is not negative.
    fn amount(&mut self, expr: &Arc<Expr>) -> Option<f64> {
        let value = self.number(expr)?;
        if value >= 0.0 && value.is_finite() {
            return Some(value);
        }
        let message = format!("this is {value}, but it must not be negative");
        self.error(code::BAD_VALUE, message, expr.span())
    }

    fn number(&mut self, expr: &Arc<Expr>) -> Option<f64> {
        self.elaborator.scopes.number(self.scope, &Value::Expr(Arc::clone(expr)))
    }

    /// An assignment in `LOGIC:`.
    fn assign(&mut self, name: &Word, formula: &Formula) -> Option<()> {
        let wire = self.logic(formula)?;
        let output = self.outputs.iter().position(|output| *output == name.text);
        let is_repeated = output.is_some_and(|output| self.sources[output].is_some());
        if is_repeated || output.is_none() && self.input(&name.text).is_some() {
            let what = if is_repeated { "already has an expression" } else { "is an input" };
            let message = format!("`{}` {what}", name.text);
            return self.error(code::BAD_VALUE, message, name.span);
        }
        if let Some(output) = output {
            self.sources[output] = Some(wire);
        }
        self.wires.insert(name.text.clone(), wire);
        Some(())
    }

    /// Adds the gates of a logic expression.
    fn logic(&mut self, formula: &Formula) -> Option<Wire> {
        let mut wires: Vec<Wire> = Vec::with_capacity(formula.terms.len());
        for (term, span) in &formula.terms {
            let step = match term {
                Term::Name(name) => {
                    wires.push(self.wire(name, *span)?);
                    continue;
                }
                Term::Level(letter) => {
                    let level = constant(letter.encode_utf8(&mut [0; 4]));
                    wires.push(Wire::Level(level.unwrap_or(Level::Unknown)));
                    continue;
                }
                Term::Not(operand) => {
                    let operands = vec![wires[*operand]];
                    Step { function: Function::Or, inverted: true, operands }
                }
                Term::Join(join, operands) => {
                    let operands = operands.iter().map(|&operand| wires[operand]).collect();
                    Step { function: function(*join), inverted: false, operands }
                }
                Term::Compare(..) | Term::Call(..) => {
                    let message = "a logic expression has only the operators `~`, `&`, `^` and `|`";
                    return self.error(code::BAD_VALUE, message, *span);
                }
            };
            self.behavior.steps.push(step);
            wires.push(Wire::Step(self.behavior.steps.len() - 1));
        }
        wires.pop()
    }

    /// What a name means in a logic expression: the last assignment, or else an
    /// input, or else a level.
    fn wire(&mut self, name: &str, span: Span) -> Option<Wire> {
        let known = self.wires.get(name).copied();
        let known = known.or_else(|| self.input(name).map(Wire::Input));
        known.or_else(|| constant(name).map(Wire::Level)).or_else(|| {
            let message = format!("`{name}` is no input, and nothing is assigned to it before");
            self.error(code::BAD_REFERENCE, message, span)
        })
    }

    /// An assignment in `BOOLEAN:`.
    fn define(&mut self, name: &Word, formula: &Formula) -> Option<()> {
        let test = self.condition(formula)?;
        if self.input(&name.text).is_some() || self.outputs.contains(&name.text) {
            let message = format!("`{}` is a node, so it cannot be a variable", name.text);
            return self.error(code::BAD_VALUE, message, name.span);
        }
        self.variables.insert(name.text.clone(), test);
        Some(())
    }

    fn test(&mut self, test: Test, of_output: bool) -> Meaning {
        self.behavior.tests.push(test);
        self.of_output.push(of_output);
        Meaning::Test(self.of_output.len() - 1)
    }

    /// Adds the conditions of a boolean expression and returns the last one.
    fn condition(&mut self, formula: &Formula) -> Option<usize> {
        let mut found: Vec<(Meaning, Span)> = Vec::with_capacity(formula.terms.len());
        for (term, span) in &formula.terms {
            let meaning = match term {
                Term::Name(name) => self.meaning(name, *span)?,
                Term::Level(letter) => {
                    let level = constant(letter.encode_utf8(&mut [0; 4]));
                    Meaning::Side(Side::Constant(level.unwrap_or(Level::Unknown)))
                }
                Term::Not(operand) => {
                    let operand = self.truth(found[*operand])?;
                    self.test(Test::Not(operand), self.of_output[operand])
                }
                Term::Join(join, operands) => {
                    let operands = operands.iter().map(|&operand| self.truth(found[operand]));
                    let operands = operands.collect::<Option<Vec<_>>>()?;
                    let of_output = operands.iter().any(|&operand| self.of_output[operand]);
                    self.test(Test::Join(function(*join), operands), of_output)
                }
                Term::Compare(is_equal, left, right) => {
                    self.comparison(*is_equal, [found[*left], found[*right]])?
                }
                Term::Call(name, node, within) => self.changed(name, node, within, *span)?,
            };
            found.push((meaning, *span));
        }
        let last = found.pop()?;
        self.truth(last)
    }

    fn comparison(&mut self, is_equal: bool, sides: [(Meaning, Span); 2]) -> Option<Meaning> {
        match sides.map(|(meaning, _)| meaning) {
            [Meaning::Side(left), Meaning::Side(right)] => {
                Some(self.test(Test::Level(is_equal, [left, right]), false))
            }
            [Meaning::Test(left), Meaning::Test(right)] => {
                let of_output = self.of_output[left] || self.of_output[right];
                Some(self.test(Test::Same(is_equal, [left, right]), of_output))
            }
            _ => {
                let message = "a level can only be compared with another level";
                self.error(code::BAD_VALUE, message, sides[0].1)
            }
        }
    }

    /// The place of a condition, unless the term is only a level.
    fn truth(&mut self, (meaning, span): (Meaning, Span)) -> Option<usize> {
        match meaning {
            Meaning::Test(test) => Some(test),
            Meaning::Side(_) => {
                let message = "this is a level, not a condition; compare it, as in `clk == '1`";
                self.error(code::BAD_VALUE, message, span)
            }
        }
    }

    /// What a name means in a boolean expression.
    fn meaning(&mut self, name: &str, span: Span) -> Option<Meaning> {
        if let Some(&test) = self.variables.get(name) {
            return Some(Meaning::Test(test));
        }
        if let Some(input) = self.input(name) {
            return Some(Meaning::Side(Side::Input(input)));
        }
        if let Some(level) = constant(name) {
            return Some(Meaning::Side(Side::Constant(level)));
        }
        if matches!(name, "true" | "false") {
            return Some(self.test(Test::Constant(name == "true"), false));
        }
        if let Some(test) = transition(name) {
            return Some(self.test(test, true));
        }
        let message = format!("`{name}` is no input, no function and no variable assigned before");
        self.error(code::BAD_REFERENCE, message, span)
    }

    /// `changed(node, time)`.
    fn changed(
        &mut self,
        name: &str,
        node: &Word,
        within: &Arc<Expr>,
        span: Span,
    ) -> Option<Meaning> {
        let edge = match name {
            "changed" => None,
            "changed_lh" => Some(true),
            "changed_hl" => Some(false),
            _ => {
                let message = format!(
                    "there is no function `{name}`; use `changed`, `changed_lh` or `changed_hl`"
                );
                return self.error(code::BAD_REFERENCE, message, span);
            }
        };
        let (input, within) = (self.needed_input(node)?, self.amount(within)?);
        Some(self.test(Test::Changed { input, edge, within }, false))
    }

    fn enable(&mut self, enable: &Enable) -> Option<(usize, bool)> {
        let input = self.needed_input(&enable.node)?;
        // The name may also belong to a path.
        let mut enables = self.enables.clone();
        let found = enables.find(|&place| self.inputs[place] == self.inputs[input]);
        let Some(place) = found else {
            let message = format!("`{}` is not one of the enable nodes", enable.node.text);
            return self.error(code::WRONG_PORTS, message, enable.node.span);
        };
        Some((place, enable.is_high))
    }

    /// An assignment in `PINDLY:` or `TRISTATE:`.
    fn delay(
        &mut self,
        enable: Option<(usize, bool)>,
        outputs: &[Word],
        delay: &Delay,
    ) -> Option<()> {
        let path = Path { enable, rule: self.behavior.rules.len() };
        let rule = self.rule(delay)?;
        self.behavior.rules.push(rule);
        for word in outputs {
            let mut places = self.outputs.iter().enumerate();
            let place = places.find(|(_, output)| **output == word.text).map(|(place, _)| place);
            let message = match place {
                Some(place) if self.paths[place].is_none() => {
                    self.paths[place] = Some(path);
                    continue;
                }
                Some(_) => format!("the output `{}` already has a delay", word.text),
                None => format!("`{}` is no output of this device", word.text),
            };
            return self.error(code::WRONG_PORTS, message, word.span);
        }
        Some(())
    }

    fn rule(&mut self, delay: &Delay) -> Option<Rule<[Option<f64>; 3]>> {
        match delay {
            Delay::Times(times) => {
                let mut values = [None; 3];
                for (value, time) in values.iter_mut().zip(times) {
                    // -1 stands for a delay that is not known.
                    if self.number(time)? != -1.0 {
                        *value = Some(self.amount(time)?);
                    }
                }
                Some(Rule::Delay(values))
            }
            Delay::Case(cases, last) => {
                let mut rules = Vec::with_capacity(cases.len());
                for (condition, delay) in cases {
                    rules.push((self.condition(condition)?, self.rule(delay)?));
                }
                Some(Rule::Case(rules, Box::new(self.rule(last)?)))
            }
        }
    }
}
