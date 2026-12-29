//! Processes, those that `fork` starts, and `disable`, which stops them.

use std::collections::HashSet;
use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::path::last;
use super::scope::{ScopeId, Symbol};
use super::{Elaborator, Leave, Routine};
use crate::design::{Code, CodeId, Extent, Op, Process, SignalId};
use crate::problem::Checked;
use crate::tree::{Declaration, Join, Statement, Word};

impl Elaborator<'_> {
    /// Begins the code of a process that starts at time zero.
    pub(super) fn begin_process(&mut self) {
        self.code = Code::default();
        self.design.codes.push(Code::default());
        let code = CodeId(self.design.codes.len() as u32 - 1);
        self.present = self.design.processes.len() as u32;
        self.state.owner = self.present;
        self.design.processes.push(Process {
            code,
            start: 0,
            parent: None,
            frame: None,
            program: self.state.program,
        });
    }

    pub(super) fn end_process(&mut self) {
        let code = std::mem::take(&mut self.code);
        let process = self.design.processes[self.present as usize];
        self.design.codes[process.code.index()] = code;
    }

    /// Runs `work` for signals that belong to no process alone.
    pub(super) fn apart<T>(&mut self, work: impl FnOnce(&mut Self) -> T) -> T {
        let outer = self.state.frame.take();
        let result = work(self);
        self.state.frame = outer;
        result
    }

    /// Collects the signals that `work` makes, for a frame.
    pub(super) fn collected<T>(
        &mut self,
        work: impl FnOnce(&mut Self) -> Checked<T>,
    ) -> Checked<(T, Vec<SignalId>)> {
        let outer = self.state.frame.replace(Vec::new());
        let result = work(self);
        let signals = std::mem::replace(&mut self.state.frame, outer).unwrap_or_default();
        Ok((result?, signals))
    }

    /// Runs `work`, which declares variables. If `is_shared`, several processes can have them at the
    /// same time, and each time the process comes here, they begin a new life.
    pub(super) fn framed(
        &mut self,
        is_shared: bool,
        place: Place,
        work: impl FnOnce(&mut Self) -> Checked<()>,
    ) -> Checked<Option<u32>> {
        if !is_shared || self.routine.is_some_and(|routine| !routine.can_wait()) {
            return work(self).map(|()| None);
        }
        let frame = self.design.frames.len() as u32;
        self.design.frames.push(Vec::new());
        self.push(Op::Enter(frame), place)?;
        self.design.frames[frame as usize] = self.collected(work)?.1;
        Ok(Some(frame))
    }

    /// The variables of a block, whose statements have a `fork` that nobody waits for if `is_shared`.
    pub(super) fn block_variables(
        &mut self,
        scope: ScopeId,
        declarations: &[Declaration],
        is_shared: bool,
    ) -> Checked<()> {
        let is_automatic = |declaration: &Declaration| matches!(declaration, Declaration::Signals { kind, .. } if kind.is_automatic == Some(true));
        // The uses of a static task share its variables, also those of its blocks.
        let is_static = self.routine == Some(Routine::Task) && self.state.automatic.is_none();
        let is_shared = !declarations.is_empty()
            && (is_shared || is_static && declarations.iter().any(is_automatic));
        let frame = self.framed(is_shared && self.around.is_system, Place::START, |this| {
            this.local_variables(scope, declarations, false)
        })?;
        if let Some(frame) = frame {
            self.state.block_frames.insert(scope, frame);
        }
        Ok(())
    }

    /// Notes something that an automatic variable of several processes cannot do.
    pub(super) fn note_event(&mut self, signals: Vec<SignalId>, what: &'static str, place: Place) {
        if self.around.is_system && !signals.is_empty() {
            self.state.timeless.push((signals, what, place));
        }
    }

    /// Refuses what [`Elaborator::note_event`] has found, once all frames are known.
    pub(super) fn finish_frames(&mut self) {
        let framed: HashSet<SignalId> = self.design.frames.iter().flatten().copied().collect();
        for (signals, what, place) in std::mem::take(&mut self.state.timeless) {
            if signals.iter().any(|signal| framed.contains(signal)) {
                let what = format!("{what} an automatic variable that several processes have");
                self.report(
                    Problem::unsupported(place, what)
                        .with_help("a `static` variable, or one of the module, can do that"),
                );
            }
        }
    }

    /// Every statement of a `fork` becomes a process, whose steps lie among those around it.
    pub(super) fn fork(
        &mut self,
        scope: ScopeId,
        statements: &[Statement],
        join: Join,
        place: Place,
    ) -> Checked<()> {
        self.no_function(place, "a `fork`")?;
        if statements.is_empty() {
            return Ok(());
        }
        self.design.has_loose_forks |= join != Join::All;
        let outside = self.state.outside;
        if join != Join::All {
            self.state.outside = self.state.references.len();
        }
        // What runs in a copy starts copies.
        let is_shared = join != Join::All || self.state.frame.is_some();
        let parent = self.present;
        let code = self.design.processes[parent as usize].code;
        let fork = self.push(Op::Jump(0), place)?;
        // Nobody can jump out of a part, as its end is a matter of the process around it.
        let blocks = std::mem::take(&mut self.blocks);
        let mut children = Vec::new();
        for statement in statements {
            self.present = self.design.processes.len() as u32;
            children.push(self.present);
            let process = Process {
                code,
                start: self.code.next(),
                parent: Some(parent),
                frame: None,
                program: self.state.program,
            };
            self.design.processes.push(process);
            if is_shared {
                let frame = self.collected(|this| this.statement(scope, statement))?.1;
                self.design.processes[self.present as usize].frame =
                    Some(self.design.frames.len() as u32);
                self.design.frames.push(frame);
            } else {
                self.statement(scope, statement)?;
            }
            self.push(Op::End, statement.place)?;
        }
        (self.present, self.blocks, self.state.outside) = (parent, blocks, outside);
        self.code.ops[fork] = Op::Fork(children.into(), self.code.next(), join);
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
            let block = (self.blocks[at].home, self.blocks[at].name.clone());
            self.blocks[at].jumps.push(jump);
            if self.routine.is_none_or(Routine::can_wait) {
                let code = self.design.processes[self.present as usize].code;
                self.leaps.push((code, jump, block));
            }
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
        self.finish_leaps();
    }

    /// A process that disables the block or task around it jumps to its end. That is not enough if
    /// others can be in there too, or if a `fork` in it has started something that nobody waits for.
    fn finish_leaps(&mut self) {
        for (code, at, block) in std::mem::take(&mut self.leaps) {
            let Some(extents) = self.extents.get(&block) else { continue };
            if extents.len() > 1 || self.design.has_loose_forks {
                let number = self.design.extents.len() as u32;
                if let Some(op) = self.design.codes[code.index()].ops.get_mut(at) {
                    *op = Op::Disable(number);
                }
                self.design.extents.push(extents.clone());
            }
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
            // As in `find_routine`.
            at = at.and_then(|at| self.scope(at).parent);
        }
        let message = format!("there is no block or task `{}` here", word.text);
        Err(Problem::error(code::UNKNOWN_NAME, word.place, message).into())
    }
}
