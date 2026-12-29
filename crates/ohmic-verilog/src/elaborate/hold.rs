//! `force`, `release` and the procedural `assign` and `deassign`.

use ohmic_veriloga::{Place, Problem, code};

use super::Elaborator;
use super::scope::{Role, ScopeId};
use crate::design::{Fill, Hold, HoldPart, Holding, Op, SignalId, Target, Watch};
use crate::problem::Checked;
use crate::tree::{Assignment, Expr, ExprKind};

impl Elaborator<'_> {
    pub(super) fn hold(
        &mut self,
        scope: ScopeId,
        assignment: &Assignment,
        is_force: bool,
        place: Place,
    ) -> Checked<()> {
        let target = self.held_target(scope, &assignment.target, is_force, place)?;
        if self.kind_of(scope, &assignment.target)?.is_some_and(|data| data.is_pooled()) {
            let what = "`force` of a string or of something whose size changes";
            return Err(Problem::unsupported(place, what).into());
        }
        let value = self.value_for(scope, &assignment.target, &target, &assignment.value)?;
        let index = self.design.holds.len() as u32;
        let mine =
            self.apart(|this| this.signal(u64::from(target.width), Fill::Zero, None, place))?;
        let mut low = target.width;
        let mut parts = Vec::new();
        for (at, part) in target.parts.iter().enumerate() {
            low -= part.width;
            let start = part.fixed().ok_or_else(|| Self::moving_part(place))?;
            self.can_hold(part.signal, place)?;
            if let Some(holding) = &mut self.design.signals[part.signal.index()].holding {
                holding.holds.push((index, at as u32));
            }
            parts.push(HoldPart { signal: part.signal, start, width: part.width, low });
        }
        self.design.holds.push(Hold { parts, value, is_force, place, mine });
        let mut reads = Vec::new();
        self.design.reads(value, &mut reads);
        self.note_event(reads.clone(), "`force` or `assign` with", place);
        reads.into_iter().for_each(|signal| self.watch(signal, Watch::Hold(index)));
        self.push(Op::Hold(index), place).map(drop)
    }

    pub(super) fn release(
        &mut self,
        scope: ScopeId,
        target: &Expr,
        is_force: bool,
        place: Place,
    ) -> Checked<()> {
        let target = self.held_target(scope, target, is_force, place)?;
        self.push(Op::Release(Box::new(target), is_force), place).map(drop)
    }

    /// Prepares the masks and values of a signal that something can hold.
    fn can_hold(&mut self, id: SignalId, place: Place) -> Checked<()> {
        let signal = self.design.signal(id);
        if signal.holding.is_some() {
            return Ok(());
        }
        let (width, fill) = (u64::from(signal.width), signal.fill);
        let mut add = |fill| self.signal(width, fill, None, place);
        let holding = Holding {
            forced: add(Fill::Zero)?,
            assigned: add(Fill::Zero)?,
            beneath: add(fill)?,
            given: add(fill)?,
            holds: Vec::new(),
        };
        self.design.signals[id.index()].holding = Some(Box::new(holding));
        Ok(())
    }

    /// What is held. `force` takes nets as well, also in one pair of braces with variables.
    fn held_target(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
        is_force: bool,
        place: Place,
    ) -> Checked<Target> {
        self.no_function(place, "a statement that holds a value")?;
        let count = self.state.writes.len();
        let parts = match &expr.kind {
            ExprKind::Concat(parts) if is_force => &parts[..],
            _ => std::slice::from_ref(expr),
        };
        let mut all = Target { parts: Vec::new(), width: 0, is_text: false };
        for part in parts {
            let other = self.named(scope, part)?;
            let part = other.as_ref().unwrap_or(part);
            let role = match &part.kind {
                ExprKind::Name(word, _) if is_force => self.view(scope, word)?.role,
                _ => Role::Variable,
            };
            let role = if role == Role::Net { Role::Net } else { Role::Variable };
            let target = self.target(scope, part, role)?;
            all.width += target.width;
            all.parts.extend(target.parts);
        }
        // Not the process but the statement holds it, which the rules for writers leave out.
        self.state.writes.truncate(count);
        if all.parts.iter().any(|part| part.fixed().is_none()) {
            return Err(Self::moving_part(place));
        }
        Ok(all)
    }

    fn moving_part(place: Place) -> Box<Problem> {
        let message = "the place of what is held must be constant and inside of its signal";
        Problem::error(code::BAD_CONSTANT, place, message).into()
    }
}
