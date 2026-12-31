//! Tests of the compiler without device models, so that they show exactly what
//! the models receive.

mod alter;
mod bins;
mod buffers;
mod changes;
mod code_models;
mod commands;
mod context;
mod diagnostics;
mod dialects;
mod digital;
mod draws;
mod elements;
mod files;
mod numerical;
mod outlines;
mod parasitics;
mod scale;
mod scopes;
mod shrink;

use ohmic_base::Unknown;
use ohmic_device::{BoundExpression, ExpressionInputs, ParamSet};

use super::*;

/// A netlist after elaboration.
struct Compiled {
    elaborator: Elaborator,
    parameters: HashMap<String, f64>,
    diagnostics: Vec<Diagnostic>,
    text: String,
}

/// Compiles `body` below a title line.
fn compile(body: &str) -> Compiled {
    compile_with(body, &[])
}

fn compile_with(body: &str, overrides: &[(&str, f64)]) -> Compiled {
    compile_in(body, overrides, &LoadContext::default())
}

fn compile_in(body: &str, overrides: &[(&str, f64)], context: &LoadContext) -> Compiled {
    let text = format!("title\n{body}\n");
    let changes = Changes::default();
    let parsed = Parsed::read(PathBuf::from("/nowhere/test.cir"), text.clone(), &changes, context);
    let Parsed { sources, reports, tree, .. } = parsed;
    let overrides: Vec<_> =
        overrides.iter().map(|&(name, value)| (name.to_owned(), value)).collect();
    let (mut elaborator, parameters) =
        match elaborate(&sources, reports, Cow::Owned(tree), &overrides, &changes, context) {
            Ok(done) => done,
            Err(reports) => (Elaborator::new(reports, true), HashMap::new()),
        };
    let diagnostics = std::mem::take(&mut elaborator.scopes.reports).finish();
    Compiled { elaborator, parameters, diagnostics, text }
}

/// Compiles a netlist that must be free of errors and warnings.
fn clean(body: &str) -> Compiled {
    let compiled = compile(body);
    assert!(compiled.diagnostics.is_empty(), "{body}\n{:#?}", compiled.diagnostics);
    compiled
}

/// The codes and marked text of all diagnostics.
fn problems(body: &str) -> Vec<(&'static str, String)> {
    compile(body).problems()
}

impl Compiled {
    fn problems(&self) -> Vec<(&'static str, String)> {
        let marked =
            |span: Span| self.text[span.start as usize..span.end as usize].trim_end().to_owned();
        self.diagnostics.iter().map(|found| (found.code, marked(found.span))).collect()
    }

    fn spec(&self, name: &str) -> &ElementSpec {
        let mut specs = self.elaborator.drafts.iter().map(|draft| &draft.spec);
        specs.find(|spec| spec.name == name).unwrap_or_else(|| panic!("no element {name}"))
    }

    fn node(&self, name: &str) -> Unknown {
        self.elaborator.nodes[name]
    }

    /// Nodes of an element by name.
    fn terminals(&self, name: &str) -> Vec<&str> {
        self.spec(name).terminals.iter().map(|node| self.node_name(*node)).collect()
    }

    fn node_name(&self, node: Unknown) -> &str {
        let found = self.elaborator.nodes.iter().find(|(_, known)| **known == node);
        found.map_or("0", |(name, _)| name)
    }

    /// The branch that carries the current of an element.
    fn branch(&self, name: &str) -> Unknown {
        self.elaborator.elements[name].branch.unwrap()
    }

    /// The value of a resistor.
    fn ohms(&self, name: &str) -> f64 {
        match self.spec(name).kind {
            ohmic_device::ElementKind::Resistor { value: Some(value) } => value,
            ref other => panic!("{other:?}"),
        }
    }

    /// Evaluates a behavioural source with the given unknowns.
    fn evaluate(&self, name: &str, known: &[(Unknown, f64)]) -> (f64, Vec<(Unknown, f64)>) {
        use ohmic_device::ElementKind::{BehavioralCurrent, BehavioralVoltage};
        let (BehavioralCurrent(expr) | BehavioralVoltage(expr)) = &self.spec(name).kind else {
            panic!("{:?}", self.spec(name).kind);
        };
        run(expr.as_ref(), known)
    }
}

fn run(expr: &dyn BoundExpression, known: &[(Unknown, f64)]) -> (f64, Vec<(Unknown, f64)>) {
    let value = |unknown: &Unknown| known.iter().find(|(name, _)| name == unknown).unwrap().1;
    let values: Vec<f64> = expr.unknowns().iter().map(value).collect();
    let mut slopes = vec![0.0; values.len()];
    let inputs = ExpressionInputs { values: &values, time: 0.5, temperature: 27.0, frequency: 0.0 };
    let result = expr.eval(&inputs, &mut slopes);
    (result, expr.unknowns().iter().copied().zip(slopes).collect())
}

/// Shows parameters as `name=value`.
fn show(params: &ParamSet) -> String {
    use ohmic_device::ParamValue::{List, Number, Text};
    let show = |(name, value): (&str, &_)| match value {
        Number(value) => format!("{name}={value}"),
        List(values) => format!("{name}={values:?}"),
        Text(text) => format!("{name}={text}"),
    };
    params.iter().map(show).collect::<Vec<_>>().join(" ")
}
