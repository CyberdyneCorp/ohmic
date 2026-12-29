//! `N`: elements whose model comes from a file.

use ohmic_base::Unknown;
use ohmic_device::outside::COPIES;
use ohmic_device::{ElementKind, ParamSet, ParamValue};
use ohmic_syntax::Value;

use super::Parts;
use crate::code;
use crate::elaborate::Elaborator;
use crate::link::Link;

impl Elaborator {
    /// `N` has three meanings: a digital module, a digital input of `PSpice`, or a device
    /// with a model in Verilog-A.
    pub(super) fn file_element(&mut self, parts: Parts<'_>) -> Option<()> {
        if let Some(module) = self.digital_module(&parts) {
            self.verilog(parts, module)
        } else if self.is_digital_input(&parts) {
            self.digital_input(parts)
        } else {
            self.outside(parts)
        }
    }

    /// `nname nodes model [name=value ...]`. The model decides how many nodes
    /// it takes and which parameters it has.
    fn outside(&mut self, mut parts: Parts<'_>) -> Option<()> {
        // An element with a module does not come here, but one that means to have one may.
        let kinds: Vec<String> =
            self.scopes.outside.kinds().into_iter().chain(self.scopes.modules.names()).collect();
        if kinds.is_empty() {
            let message = "an `N` element needs a model from a file, and `.hdl` names none";
            self.scopes.missing_model(message, parts.span);
            return None;
        }
        let Some(Value::Word(model)) = parts.args.positional.pop_last() else {
            self.too_short(&parts);
            return None;
        };
        let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
        let model = self.scopes.model(parts.scope, &model, &kinds)?;
        let mut terminals: Vec<Unknown> = Vec::new();
        for value in std::mem::take(&mut parts.args.positional) {
            terminals.push(self.terminal(parts.scope, &value)?);
        }
        if terminals.is_empty() && self.scopes.outside.has_terminals(&model.kind) {
            self.too_short(&parts);
            return None;
        }
        let mut params = self.any_params(&mut parts)?;
        // Only the model knows whether its `m` is a multiplier.
        let copies = self.scopes[parts.scope].multiplier;
        if copies != 1.0 {
            params.set(COPIES, ParamValue::Number(copies));
        }
        self.finish(parts, ElementKind::Outside, &terminals, Some(model), params, Link::None)
    }

    /// Reads the parameters without knowing their names.
    fn any_params(&mut self, parts: &mut Parts<'_>) -> Option<ParamSet> {
        let mut params = ParamSet::default();
        let mut complete = true;
        for (key, values) in std::mem::take(&mut parts.args.assigned) {
            let name = &key.name.text;
            if !key.arguments.is_empty() {
                let message = format!("`{name}(...)` is not a parameter");
                self.scopes.error(code::UNKNOWN_PARAMETER, message, key.name.span);
                complete = false;
            } else if let Some(value) = self.scopes.parameter_value(parts.scope, values) {
                params.set(name.clone(), value);
            } else {
                complete = false;
            }
        }
        complete.then_some(params)
    }
}
