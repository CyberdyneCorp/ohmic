//! Functions whose value depends on the past: `ddt`, `idt` and `sdt`.
//!
//! An expression has no memory. The environment provides a quantity of the
//! circuit that has this value, and the expression reads it like a voltage.

use ohmic_base::{Diagnostic, Span};

use super::compile::{Compiled, Compiler, Operand};
use super::program::Program;
use crate::code;

/// What a quantity with a memory makes of an expression.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Memory {
    /// Its derivative by time.
    Derivative,
    /// The same as [`SLOPE`].
    Slope,
    /// Its integral over time.
    Integral {
        /// The value at an operating point, where a transient analysis starts.
        initial: f64,
    },
}

/// The function for the slope of the voltage in `i = C dv/dt` or of the current in
/// `v = L di/dt`. No netlist can name or redefine it. Its value is that of `ddt`, but
/// is integrated like the charge of any other capacitor.
pub const SLOPE: &str = "#slope";

impl Compiler<'_> {
    /// Calls a function with a memory. `None` when `name` is another function.
    pub(super) fn memory_call(
        &mut self,
        name: &str,
        arguments: &[Operand],
        span: Span,
    ) -> Option<Compiled> {
        let error = |code, message: String| Some(Err(Diagnostic::error(code, message, span)));
        let memory = match (name, arguments) {
            ("ddt" | SLOPE, [Operand::Constant(_)]) => return Some(Ok(Operand::Constant(0.0))),
            ("ddt", [_]) => Memory::Derivative,
            (SLOPE, [_]) => Memory::Slope,
            ("idt" | "sdt", [_]) => Memory::Integral { initial: 0.0 },
            ("idt" | "sdt", [_, Operand::Constant(initial)]) => {
                Memory::Integral { initial: *initial }
            }
            ("idt" | "sdt", [_, Operand::Fault(fault)]) => {
                return Some(Ok(Operand::Fault(fault.clone())));
            }
            ("idt" | "sdt", [_, _]) => {
                let message = format!("the initial value of `{name}` must be a constant");
                return error(code::BAD_ARGUMENTS, message);
            }
            ("idt" | "sdt", [_, _, _]) => {
                let message = format!("`{name}` with a third argument, a reset, is not supported");
                return error(code::UNSUPPORTED_FUNCTION, message);
            }
            ("ddt" | "idt" | "sdt", _) => {
                let count = if name == "ddt" { "one argument" } else { "one or two arguments" };
                let message = format!("`{name}` takes {count}, but {} were given", arguments.len());
                return error(code::BAD_ARGUMENTS, message);
            }
            _ => return None,
        };
        let argument = match &arguments[0] {
            Operand::Constant(value) => Program::of_constant(*value),
            Operand::Step(step) => {
                // Each call looks through all the steps before it.
                if let Err(error) = self.count_work(*step, span) {
                    return Some(Err(error));
                }
                Program::ending_at(&self.steps, *step)
            }
            fault @ Operand::Fault(_) => return Some(Ok(fault.clone())),
        };
        let symbol = self.environment.remember(name, memory, argument, span);
        Some(symbol.map(|symbol| self.symbol(symbol)))
    }
}

/// The error where there is no circuit that could hold the value.
#[must_use]
pub fn no_memory(name: &str, span: Span) -> Diagnostic {
    let message = format!(
        "the function `{name}` is not supported here, only in the expression of a source or of \
         the value of a resistor, capacitor or inductor"
    );
    Diagnostic::error(code::UNSUPPORTED_FUNCTION, message, span)
}
