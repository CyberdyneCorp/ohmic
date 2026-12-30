//! `.pac` and `.pxf`: small signals around a steady state.

use ohmic_device::{ConversionRequest, ElementKind, TransferRequest};
use ohmic_syntax::{Arg, Command};

use super::periodic::Tones;
use crate::args::Flat;
use crate::code;
use crate::elaborate::Elaborator;
use crate::scope::ScopeId;

const PAC_USAGE: [&str; 2] = [
    "dec|oct|lin points start stop fund=f1 harmonics=... [f2=...] [harmonics2=...] [order=...] \
     [points=...] [iterations=...] [harmonic=...] [harmonic2=...] [input=...] [input2=...]",
    "dec|oct|lin points start stop fund=frequency harmonics=... [points=...] [iterations=...] \
     [harmonic=...] [input=...]",
];
const PXF_USAGE: [&str; 2] = [
    "v(out) dec|oct|lin points start stop fund=f1 harmonics=... [f2=...] [harmonics2=...] \
     [order=...] [points=...] [iterations=...] [harmonic=...] [harmonic2=...] [input=...] \
     [input2=...]",
    "v(out) dec|oct|lin points start stop fund=frequency harmonics=... [points=...] \
     [iterations=...] [harmonic=...] [input=...]",
];

impl Elaborator {
    /// `.pac dec points start stop fund=... harmonics=...`: the form of `.ac`, with the settings of
    /// the steady state and the products by name.
    pub(super) fn periodic_ac(
        &mut self,
        scope: ScopeId,
        command: &Command,
    ) -> Option<ConversionRequest> {
        self.conversion(scope, command, &command.args, PAC_USAGE)
    }

    /// `.pxf v(out[,reference]) dec points start stop fund=... harmonics=...`: the same with an
    /// output, for all voltage and current sources of the circuit.
    pub(super) fn periodic_transfer(
        &mut self,
        scope: ScopeId,
        command: &Command,
    ) -> Option<TransferRequest> {
        let (output, rest) = self.noise_output(scope, command, PXF_USAGE[0])?;
        let conversion = self.conversion(scope, command, rest, PXF_USAGE)?;
        let is_source = |kind: &ElementKind| {
            matches!(kind, ElementKind::VoltageSource(_) | ElementKind::CurrentSource(_))
        };
        let specs = self.drafts.iter().map(|draft| &draft.spec);
        let sources = specs.filter(|spec| is_source(&spec.kind)).map(|spec| spec.name.clone());
        Some(TransferRequest { output, sources: sources.collect(), conversion })
    }

    fn conversion(
        &mut self,
        scope: ScopeId,
        command: &Command,
        args: &[Arg],
        usages: [&str; 2],
    ) -> Option<ConversionRequest> {
        let mut flat = Flat::new(args);
        let sweep = self.frequencies(scope, command, &mut flat.positional)?;
        if flat.positional.len() > 0 {
            return self.refuse(command, usages[0]);
        }
        let Tones { steady, product, input } = self.tone_settings(scope, command, &flat, usages)?;
        if steady.oscillator.is_some() {
            let message = "a small signal moves the phase of an oscillator without a limit, so there is \
                           no transfer function; `.pnoise` finds its phase noise";
            self.scopes.error(code::BAD_VALUE, message, command.name.span);
            return None;
        }
        let input = input.unwrap_or(product);
        self.check_products_of(command, &steady, &[product, input])?;
        Some(ConversionRequest { sweep, product, input, steady })
    }
}
