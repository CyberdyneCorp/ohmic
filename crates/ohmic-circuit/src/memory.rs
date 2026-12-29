//! `ddt` and `idt` in the expression of an element. Each becomes an unknown of
//! the circuit that a device of its own decides.

use ohmic_base::{Diagnostic, Span, Unknown};
use ohmic_device::{ElementKind, ElementSpec, Layout as _, ParamSet};
use ohmic_syntax::expr::no_memory;
use ohmic_syntax::{Memory, Program, Symbol};

use crate::bind::{Bound, Circuit};
use crate::elaborate::{Elaborator, ElementInfo};
use crate::link::Link;

/// One quantity with a memory.
pub(crate) struct Remembered {
    memory: Memory,
    /// What it remembers. Its inputs are those of the whole expression.
    argument: Program,
    /// The unknown with its value.
    result: Unknown,
    /// Name of that unknown and of the device behind it.
    name: String,
    kind: ElementKind,
}

impl Circuit<'_> {
    /// The unknown that has the value of a function with a memory. The same
    /// function of the same argument is only there once.
    pub(crate) fn remembered(
        &mut self,
        name: &str,
        memory: Memory,
        argument: Program,
        span: Span,
    ) -> Result<Symbol, Diagnostic> {
        let Some(owner) = self.owner else { return Err(no_memory(name, span)) };
        let same = |known: &&Remembered| known.memory == memory && known.argument == argument;
        if let Some(known) = self.memories.iter().find(same) {
            return Ok(self.input(known.result, 1.0));
        }
        let used = argument.used_inputs();
        let place = |index| used.binary_search(&index).unwrap_or_default();
        let input = Bound::shared(
            argument.clone().with_inputs(place),
            used.iter().map(|index| self.unknowns[*index]).collect(),
            used.iter().map(|index| self.scales[*index]).collect(),
        );
        let suffix = format!("{}{}", name.trim_start_matches('#'), self.memories.len() + 1);
        let result = self.elaborator.layout.internal_node(&owner.name, &suffix);
        if !matches!(memory, Memory::Integral { .. }) {
            self.elaborator.layout.derivative(result, memory == Memory::Derivative);
        }
        let kind = match memory {
            Memory::Derivative | Memory::Slope => ElementKind::Derivative(input),
            Memory::Integral { initial } => ElementKind::Integral { input, initial },
        };
        let name = format!("{}#{suffix}", owner.name);
        self.memories.push(Remembered { memory, argument, result, name, kind });
        Ok(self.input(result, 1.0))
    }
}

impl Elaborator {
    /// Adds the devices of the quantities that the expression of `owner` needs.
    pub(crate) fn add_memories(
        &mut self,
        owner: &ElementSpec,
        span: Span,
        memories: Vec<Remembered>,
    ) {
        let mut params = ParamSet::default();
        for name in ["temp", "dtemp"] {
            if let Some(value) = owner.params.get(name) {
                params.set(name, value.clone());
            }
        }
        for Remembered { name, kind, result, .. } in memories {
            let info = ElementInfo {
                span,
                letter: 'b',
                branch: None,
                inductance: None,
                copies: 1.0,
                terminals: 0,
            };
            let (terminals, params) = (vec![result], params.clone());
            let spec = ElementSpec { name, kind, terminals, model: None, params };
            // A failure was reported, and errors prevent the use of the result.
            let _ = self.add(info, spec, Link::None);
        }
    }
}
