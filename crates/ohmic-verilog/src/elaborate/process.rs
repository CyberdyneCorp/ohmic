//! Processes, those that `fork` starts, and `disable`, which stops them.

use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::path::last;
use super::scope::{ScopeId, Symbol};
use super::{Elaborator, Leave};
use crate::design::{Code, CodeId, Extent, Op, Process};
use crate::problem::Checked;
use crate::tree::{Statement, Word};

impl Elaborator<'_> {
    /// Begins the code of a process that starts at time zero.
    pub(super) fn begin_process(&mut self) {
        self.code = Code::default();
        self.design.codes.push(Code::default());
        let code = CodeId(self.design.codes.len() as u32 - 1);
        self.present = self.design.processes.len() as u32;
        self.state.owner = self.present;
        self.design.processes.push(Process { code, start: 0, parent: None });
    }

    pub(super) fn end_process(&mut self) {
        let code = std::mem::take(&mut self.code);
        let process = self.design.processes[self.present as usize];
        self.design.codes[process.code.index()] = code;
    }

    /// Every statement of a `fork` becomes a process, whose steps lie among those around it.
    pub(super) fn fork(
        &mut self,
        scope: ScopeId,
        statements: &[Statement],
        place: Place,
    ) -> Checked<()> {
        self.no_function(place, "a `fork`")?;
        if statements.is_empty() {
            return Ok(());
        }
        let parent = self.present;
        let code = self.design.processes[parent as usize].code;
        let fork = self.push(Op::Jump(0), place)?;
        // Nobody can jump out of a part, as its end is a matter of the process around it.
        let blocks = std::mem::take(&mut self.blocks);
        let mut children = Vec::new();
        for statement in statements {
            self.present = self.design.processes.len() as u32;
            children.push(self.present);
            let process = Process { code, start: self.code.next(), parent: Some(parent) };
            self.design.processes.push(process);
            self.statement(scope, statement)?;
            self.push(Op::End, statement.place)?;
        }
        (self.present, self.blocks) = (parent, blocks);
        self.code.ops[fork] = Op::Fork(children.into(), self.code.next());
        Ok(())
    }

    /// Runs `work` for the statements of a named block or a task, which `disable` can end.
    pub(super) fn in_block(
        &mut self,
        home: ScopeId,
        name: &Arc<str>,
        work: impl FnOnce(&mut Self) -> Checked<()>,
    ) -> Checked<()> {
        let start = self.code.next();
        self.blocks.push(Leave { home, name: name.clone(), jumps: Vec::new() });
        let result = work(self);
        let jumps = self.blocks.pop().map(|block| block.jumps).unwrap_or_default();
        jumps.into_iter().for_each(|jump| self.code.land(jump));
        let extent = Extent { process: self.present, start, end: self.code.next() };
        self.extents.entry((home, name.clone())).or_default().push(extent);
        result
    }

    pub(super) fn disable(&mut self, scope: ScopeId, word: &Word, place: Place) -> Checked<()> {
        // Not a block that hides a name of a scope in between.
        let home = self.find(scope, &word.text).map(|(home, _)| home);
        let is_meant = |block: &Leave| block.name == word.text && Some(block.home) == home;
        if let Some(at) = self.blocks.iter().rposition(is_meant) {
            let jump = self.push(Op::Jump(0), place)?;
            self.blocks[at].jumps.push(jump);
            return Ok(());
        }
        self.no_function(place, "a `disable` for anything but a block around it")?;
        // The block may come later in the text.
        self.push(Op::Disable(self.disables.len() as u32), place)?;
        self.disables.push((scope, word.clone()));
        Ok(())
    }

    /// Finds what every `disable` ends, once all processes are known.
    pub(super) fn finish_disables(&mut self) {
        for (scope, word) in std::mem::take(&mut self.disables) {
            let extents = match self.stopped(scope, &word) {
                Ok(extents) => extents,
                Err(problem) => {
                    self.report(*problem);
                    continue;
                }
            };
            self.design.extents.push(extents);
        }
    }

    fn stopped(&self, scope: ScopeId, word: &Word) -> Checked<Vec<Extent>> {
        let mut at = Some(scope);
        while let Some((home, symbol)) = at.and_then(|at| self.find(at, &word.text)) {
            if let Some(found) = self.extents.get(&(home, last(&word.text).into())) {
                return Ok(found.clone());
            }
            if matches!(symbol, Symbol::Task(..)) {
                // Nobody uses this task.
                return Ok(Vec::new());
            }
            at = self.scope(home).parent;
        }
        let message = format!("there is no block or task `{}` here", word.text);
        Err(Problem::error(code::UNKNOWN_NAME, word.place, message).into())
    }
}
