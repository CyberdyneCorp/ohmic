//! Instances of user-defined primitives.

use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::Elaborator;
use super::drive::Drive;
use super::scope::{Role, ScopeId};
use crate::design::{ExprId, Fill, Node, Sequential, Watch};
use crate::primitive::Table;
use crate::problem::Checked;
use crate::tree::{Connections, Expr, Instance, Primitive, Strengths};

impl Elaborator<'_> {
    /// Places primitives. What stands behind `#` are delays here.
    pub(super) fn primitives(
        &mut self,
        scope: ScopeId,
        primitive: &Primitive,
        (delays, strengths): (&Connections, Option<Strengths>),
        instances: &[Instance],
    ) -> Checked<()> {
        let wrong = |place: Place, message: &str| -> Box<Problem> {
            let message = format!("the primitive `{}` {message}", primitive.name.text);
            Problem::error(code::BAD_ARGUMENTS, place, message).into()
        };
        for instance in instances {
            let place = instance.name.place;
            let delays: Option<Vec<Expr>> = match delays {
                Connections::Ordered(list) if list.len() <= 2 => list.iter().cloned().collect(),
                _ => None,
            };
            let delays = delays.ok_or_else(|| wrong(place, "has one or two delays"))?;
            let ends: Option<Vec<&Expr>> = match &instance.connections {
                Connections::Ordered(list) => list.iter().map(Option::as_ref).collect(),
                Connections::Named(_) | Connections::Rest(..) => None,
            };
            let ends = ends.filter(|ends| ends.len() == primitive.inputs + 1).ok_or_else(|| {
                wrong(place, &format!("has {} ports in a fixed order", primitive.inputs + 1))
            })?;
            let drive =
                Drive { strengths: strengths.unwrap_or(Strengths::STRONG), delays: &delays };
            for element in self.elements(scope, instance.range.as_ref())? {
                let ends = ends.iter().map(|end| self.share_of(scope, end, 1, element));
                let ends = ends.collect::<Checked<Vec<Expr>>>()?;
                self.primitive(scope, &primitive.table, &drive, &ends)?;
            }
        }
        Ok(())
    }

    fn primitive(
        &mut self,
        scope: ScopeId,
        table: &Arc<Table>,
        drive: &Drive<'_>,
        ends: &[Expr],
    ) -> Checked<()> {
        let place = ends[0].place;
        let mut inputs = Vec::new();
        for expr in &ends[1..] {
            let value = self.alone(scope, expr)?;
            inputs.push(self.resized(value, 1, false, expr.place)?);
        }
        let value = if table.is_sequential {
            self.sequential(table, inputs, place)?
        } else {
            self.combinational(table, inputs, place)?
        };
        self.implicit_net(scope, &ends[0])?;
        let target = self.target(scope, &ends[0], Role::Net)?;
        if target.width != 1 {
            let message = "a primitive gives a single bit";
            return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
        }
        self.drive(scope, drive, &target, value, place)
    }

    /// A list with the output for all levels of the inputs, the first input counting most.
    fn combinational(
        &mut self,
        table: &Arc<Table>,
        inputs: Vec<ExprId>,
        place: Place,
    ) -> Checked<ExprId> {
        let key = Arc::as_ptr(table) as usize;
        let known = self.outputs.get(&key).cloned();
        let outputs = if let Some(known) = known {
            known
        } else {
            let count = 3_usize.pow(inputs.len() as u32);
            self.count(count / 16 * (1 + table.rows.len() / 16), place)?;
            let mut levels = vec![0; inputs.len()];
            let outputs = (0..count).map(|index| {
                let mut rest = index;
                for level in levels.iter_mut().rev() {
                    (*level, rest) = ((rest % 3) as u8, rest / 3);
                }
                table.next(&levels, 2, None)
            });
            let outputs: Arc<[u8]> = outputs.collect();
            self.outputs.insert(key, outputs.clone());
            outputs
        };
        self.node(Node::Table(outputs, inputs.into()), 1, false, place)
    }

    fn sequential(
        &mut self,
        table: &Arc<Table>,
        inputs: Vec<ExprId>,
        place: Place,
    ) -> Checked<ExprId> {
        let index = self.design.primitives.len() as u32;
        for (at, input) in inputs.iter().enumerate() {
            let mut reads = Vec::new();
            self.design.reads(*input, &mut reads);
            for signal in reads {
                self.watch(signal, Watch::Primitive(index, at as u32));
            }
        }
        let last = self.signal(inputs.len() as u64, Fill::Unknown, None, place)?;
        let fill = match table.first {
            0 => Fill::Zero,
            1 => Fill::One,
            _ => Fill::Unknown,
        };
        let state = self.signal(1, fill, None, place)?;
        let table = table.clone();
        self.design.primitives.push(Sequential { table, inputs, last, state });
        self.node(Node::Signal(state), 1, false, place)
    }
}
