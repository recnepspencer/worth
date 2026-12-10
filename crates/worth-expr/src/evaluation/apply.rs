//! Applying a node to its evaluated children.
//!
//! Strict operators consume their operands whole. Field access passes the
//! origin through, so a later use records only the field it touched, and list
//! and record constructors keep their parts' origins, so taking one part back
//! out reads nothing else.

use crate::error::{Error, ExpressionResult};
use crate::program::Op;
use crate::syntax::{BinaryOp, UnaryOp};
use crate::width::{u32_to_usize, usize_to_u64};

use super::folds::relation;
use super::invariant::Established;
use super::machine::{Applied, Held, Machine};
use super::maps;
use super::numbers;
use super::paths::Origin;
use super::value::ExpressionValue;

/// Admission fixed every node's arity.
pub(super) fn take<const N: usize>(arguments: Vec<Held>) -> ExpressionResult<[Held; N]> {
    arguments
        .try_into()
        .ok()
        .established("admission fixes each operation's arity")
}

impl Machine {
    pub(super) fn apply(&mut self, node: u32, arguments: Vec<Held>) -> ExpressionResult<Applied> {
        let compiled = self.compiled.clone();
        let index = self.activations.last().map_or(0, |call| call.routine);
        let routine = compiled.routine(index)?;
        let program_node = routine.node(node)?;
        let ty = &program_node.ty;
        let value = match &program_node.op {
            Op::Unary(op) => {
                let [operand] = take(arguments)?;
                self.runtime.consume(&operand)?;
                match op {
                    UnaryOp::Not => ExpressionValue::bool(operand.value.as_bool() != Some(true)),
                    UnaryOp::Negate => numbers::negate(ty, &operand.value)?,
                }
            }
            Op::Binary(op) => {
                let [left, right] = take(arguments)?;
                self.runtime.consume(&left)?;
                self.runtime.consume(&right)?;
                if matches!(
                    op,
                    BinaryOp::Less
                        | BinaryOp::LessEqual
                        | BinaryOp::Greater
                        | BinaryOp::GreaterEqual
                        | BinaryOp::Equal
                        | BinaryOp::NotEqual
                ) {
                    relation(*op, left.value, right.value, &mut self.runtime.meter)?
                } else {
                    numbers::arithmetic(*op, ty, &left.value, &right.value)?
                }
            }
            Op::Field(field) => return self.field(arguments, *field).map(Applied::Ready),
            Op::List | Op::Record => {
                let items = usize_to_u64(arguments.len());
                self.runtime.meter.allocate(16 + 8 * items)?;
                let (values, origins): (Vec<_>, Vec<_>) = arguments
                    .into_iter()
                    .map(|held| (held.value, held.origin))
                    .unzip();
                let value = if program_node.op == Op::List {
                    ExpressionValue::list(values)
                } else {
                    ExpressionValue::record(values)
                };
                let origin = self.runtime.recorder.parts(origins)?;
                return Ok(Applied::Ready(Held { value, origin }));
            }
            Op::Map => {
                // Sorting reads every key whole; values keep their origins.
                for key in arguments.iter().step_by(2) {
                    self.runtime.consume(key)?;
                }
                return maps::sort(arguments, &mut self.runtime).map(Applied::Ready);
            }
            Op::Call(callee) => {
                return Ok(Applied::Call {
                    routine: routine.call(*callee)?,
                    arguments: arguments.into_boxed_slice(),
                });
            }
            Op::Builtin(builtin) => {
                let types = program_node
                    .children
                    .iter()
                    .map(|child| routine.node(*child).map(|child| &child.ty))
                    .collect::<ExpressionResult<Vec<_>>>()?;
                return self.builtin(*builtin, ty, &types, arguments);
            }
            Op::Literal(_)
            | Op::Operand(_)
            | Op::Local(_)
            | Op::Conditional
            | Op::Let
            | Op::Comprehension(_) => {
                return Err(Error::invariant("evaluated without an apply step"));
            }
        };
        Ok(Applied::Ready(Held::computed(value)))
    }

    fn field(&mut self, arguments: Vec<Held>, field: u32) -> ExpressionResult<Held> {
        let [record] = take(arguments)?;
        self.runtime.meter.read();
        let position = u32_to_usize(field);
        let items = record.value.items();
        let value = items.and_then(|items| items.get(position)).cloned();
        let value = value.established("admission reads fields of records")?;
        let origin = match &record.origin {
            Origin::Path(path) => {
                let field = self
                    .runtime
                    .recorder
                    .field(*path, field, &mut self.runtime.meter)?;
                Origin::Path(field)
            }
            Origin::Parts(parts) => parts.part(position)?,
            Origin::Computed => Origin::Computed,
        };
        Ok(Held { value, origin })
    }
}
