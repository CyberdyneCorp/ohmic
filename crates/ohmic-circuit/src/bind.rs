//! Expressions whose voltages and currents are unknowns of the circuit.

use std::sync::Arc;

use ohmic_base::{Diagnostic, Random, Span, Unknown};
use ohmic_device::{BoundExpression, ElementSpec, ExpressionInputs};
use ohmic_syntax::{
    Distribution, Environment, Expr, Function, Inputs, Memory, Probe, Program, Symbol,
};

use crate::code;
use crate::derived::DeviceQuantity;
use crate::draws::Draws;
use crate::elaborate::Elaborator;
use crate::memory::Remembered;
use crate::request::device_name;
use crate::scope::ScopeId;

/// A [`Program`] and what its inputs are.
#[derive(Clone, Debug)]
pub(crate) struct Bound {
    program: Program,
    unknowns: Vec<Unknown>,
    /// The factor on each unknown when that is not always 1.
    scales: Option<Vec<f64>>,
}

impl Bound {
    pub(crate) fn shared(
        program: Program,
        unknowns: Vec<Unknown>,
        scales: Vec<f64>,
    ) -> Arc<dyn BoundExpression> {
        let scales = scales.iter().any(|scale| *scale != 1.0).then_some(scales);
        Arc::new(Self { program, unknowns, scales })
    }
}

impl BoundExpression for Bound {
    fn unknowns(&self) -> &[Unknown] {
        &self.unknowns
    }

    fn has_frequency(&self) -> bool {
        self.program.uses_frequency()
    }

    fn eval(&self, inputs: &ExpressionInputs<'_>, derivatives: &mut [f64]) -> f64 {
        let ExpressionInputs { values, time, temperature, frequency } = *inputs;
        let Some(scales) = &self.scales else {
            let inputs = Inputs { values, time, temperature, frequency };
            return self.program.eval_with_derivatives(&inputs, derivatives);
        };
        let scaled: Vec<f64> = values.iter().zip(scales).map(|(value, by)| value * by).collect();
        let inputs = Inputs { values: &scaled, time, temperature, frequency };
        let value = self.program.eval_with_derivatives(&inputs, derivatives);
        for (derivative, by) in derivatives.iter_mut().zip(scales) {
            *derivative *= by;
        }
        value
    }
}

impl Elaborator {
    /// Resolves the names in `expr`. Every element must be known. `None` means
    /// that an error was reported or follows from one.
    pub(crate) fn bind(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
        owner: &ElementSpec,
    ) -> Option<Arc<dyn BoundExpression>> {
        let parts = self.resolve(scope, expr, Some(owner)).unwrap_or_else(|error| {
            let is_reference = matches!(error.code, code::UNKNOWN_NODE | code::BAD_REFERENCE);
            if !(self.incomplete && is_reference) {
                self.scopes.reports.push(error);
            }
            None
        })?;
        Some(Bound::shared(parts.program, parts.unknowns, parts.scales))
    }

    /// Like [`bind`](Self::bind), but hands on the error in `expr` itself. Only
    /// the expression of an element, its `owner`, can have a memory. Another one
    /// is an output, and only those have quantities of devices.
    pub(crate) fn resolve(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
        owner: Option<&ElementSpec>,
    ) -> Result<Option<Resolved>, Diagnostic> {
        self.scopes.prepare(scope, expr);
        let draws = self.scopes.draws(scope, expr.span());
        let mut circuit = Circuit {
            elaborator: self,
            scope,
            unknowns: Vec::new(),
            scales: Vec::new(),
            quantities: Vec::new(),
            failed: false,
            draws,
            owner,
            memories: Vec::new(),
        };
        let result = expr.compile(&mut circuit);
        let Circuit { unknowns, scales, quantities, failed, draws, memories, .. } = circuit;
        self.scopes.finish_draws(draws);
        match result {
            _ if failed => Ok(None),
            Ok(program) => {
                if let Some(owner) = owner {
                    if self.scopes.count_values(program.size(), expr.span()).is_none() {
                        return Ok(None);
                    }
                    self.add_memories(owner, expr.span(), memories);
                }
                let place = |input| match usize::checked_sub(input, QUANTITIES) {
                    Some(quantity) => unknowns.len() + quantity,
                    None => input,
                };
                let program = program.with_inputs(place);
                Ok(Some(Resolved { program, unknowns, scales, quantities }))
            }
            Err(error) => Err(error),
        }
    }
}

/// The first input for a quantity of a device until all inputs are known.
const QUANTITIES: usize = usize::MAX / 2;

/// An expression and what its inputs are.
pub(crate) struct Resolved {
    pub(crate) program: Program,
    /// The first inputs, and the factor on each.
    pub(crate) unknowns: Vec<Unknown>,
    pub(crate) scales: Vec<f64>,
    /// The inputs after them.
    pub(crate) quantities: Vec<DeviceQuantity>,
}

/// The environment of behavioural sources and outputs.
pub(crate) struct Circuit<'a> {
    pub(crate) elaborator: &'a mut Elaborator,
    scope: ScopeId,
    pub(crate) unknowns: Vec<Unknown>,
    pub(crate) scales: Vec<f64>,
    quantities: Vec<DeviceQuantity>,
    /// Whether a parameter without a value was used.
    failed: bool,
    draws: Draws,
    /// The element whose expression this is, unless it is an output.
    pub(crate) owner: Option<&'a ElementSpec>,
    pub(crate) memories: Vec<Remembered>,
}

impl Circuit<'_> {
    pub(crate) fn input(&mut self, unknown: Unknown, scale: f64) -> Symbol {
        let known = self.unknowns.iter().position(|known| *known == unknown);
        Symbol::Input(known.unwrap_or_else(|| {
            self.unknowns.push(unknown);
            self.scales.push(scale);
            self.unknowns.len() - 1
        }))
    }
}

impl Environment for Circuit<'_> {
    fn name(&mut self, name: &str) -> Option<Symbol> {
        match name {
            "time" => return Some(Symbol::Time),
            "temper" => return Some(Symbol::Temperature),
            "hertz" if self.owner.is_some() => return Some(Symbol::Frequency),
            _ => {}
        }
        let scopes = &self.elaborator.scopes;
        if !scopes.has_parameter(self.scope, name) {
            return None;
        }
        let value = scopes.known(self.scope, name, &mut self.draws);
        self.failed |= value.is_none();
        Some(Symbol::Constant(value.unwrap_or(f64::NAN)))
    }

    fn function(&mut self, name: &str) -> Option<Arc<Function>> {
        self.elaborator.scopes.function(self.scope, name)
    }

    fn voltage(&mut self, node: &str, span: Span) -> Result<Symbol, Diagnostic> {
        match self.elaborator.locate(self.scope, node) {
            Ok(Unknown::GROUND) => Ok(Symbol::Constant(0.0)),
            Ok(unknown) if self.elaborator.connected.contains(&unknown) => {
                Ok(self.input(unknown, 1.0))
            }
            Ok(unknown) if self.elaborator.digital.contains_key(&unknown) => {
                Err(self.elaborator.no_voltage(unknown, span))
            }
            _ => {
                let message = format!("no element connects to the node `{node}`");
                Err(Diagnostic::error(code::UNKNOWN_NODE, message, span))
            }
        }
    }

    fn current(&mut self, element: &str, span: Span) -> Result<Symbol, Diagnostic> {
        let (branch, info) = self.elaborator.measured(self.scope, element, span)?;
        // The branch carries the current of all parallel copies together, but
        // the netlist means the current of one.
        Ok(self.input(branch, 1.0 / info.copies))
    }

    fn remember(
        &mut self,
        name: &str,
        memory: Memory,
        argument: Program,
        span: Span,
    ) -> Result<Symbol, Diagnostic> {
        self.remembered(name, memory, argument, span)
    }

    fn quantity(&mut self, device: &str, quantity: &str, span: Span) -> Result<Symbol, Diagnostic> {
        if !self.is_output() {
            let message = "an element cannot depend on a quantity of a device";
            return Err(Diagnostic::error(code::BAD_REFERENCE, message, span));
        }
        let device = device_name(device).to_owned();
        let wanted = DeviceQuantity { device, quantity: quantity.to_owned() };
        let known = self.quantities.iter().position(|known| *known == wanted);
        Ok(Symbol::Input(
            QUANTITIES
                + known.unwrap_or_else(|| {
                    self.quantities.push(wanted);
                    self.quantities.len() - 1
                }),
        ))
    }

    fn is_output(&self) -> bool {
        self.owner.is_none()
    }

    fn has_probe(&self, probe: Probe, name: &str) -> bool {
        let elaborator = &*self.elaborator;
        match probe {
            Probe::Voltage => elaborator.locate(self.scope, name).is_ok_and(|node| {
                node == Unknown::GROUND
                    || elaborator.connected.contains(&node)
                    || elaborator.digital.contains_key(&node)
            }),
            Probe::Current => {
                let path = &elaborator.scopes[self.scope].path;
                elaborator.elements.contains_key(&format!("{path}{name}"))
            }
        }
    }

    fn random(&mut self) -> Option<&mut Random> {
        Some(&mut self.draws.random)
    }

    fn chosen(&mut self, distribution: &Distribution) -> Option<f64> {
        self.draws.chosen(distribution)
    }
}
