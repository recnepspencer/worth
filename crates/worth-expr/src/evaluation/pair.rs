//! A strict binary operation on two integer paths has fixed work, read
//! paths and byte charges. Share the first successful machine's evidence
//! only under the identical profile. Binding, missing operands, denials
//! and their source locations stay with the ordinary evaluator.

use std::sync::OnceLock;

use super::compile::{Compiled, Routine};
use super::{integer, ExpressionConsumption, ExpressionCost, ExpressionInputs, ExpressionValue};
use crate::program::Op;
use crate::syntax::BinaryOp;
use crate::types::{ExpressionType, IntegerType};
use crate::width::u32_to_usize;

#[derive(Debug)]
struct Path {
    slot: usize,
    field: Option<usize>,
}

impl Path {
    fn direct(routine: &Routine, at: u32) -> Option<Self> {
        let node = routine.node(at).ok()?;
        let (operand, field) = if let Op::Field(index) = node.op {
            let &[parent] = node.children.as_ref() else {
                return None;
            };
            (routine.node(parent).ok()?, Some(u32_to_usize(index)))
        } else {
            (node, None)
        };
        let Op::Operand(slot) = operand.op else {
            return None;
        };
        Some(Self {
            slot: u32_to_usize(slot),
            field,
        })
    }

    fn read(&self, compiled: &Compiled, inputs: &ExpressionInputs) -> Option<i128> {
        let (name, ty) = compiled.slots.get(self.slot)?;
        let value = inputs.checked(name, ty).ok()??;
        match self.field {
            Some(field) => value.items()?.get(field)?.as_integer(),
            None => value.as_integer(),
        }
    }
}

#[derive(Debug)]
pub(super) struct IntegerPair {
    left: Path,
    right: Path,
    operator: BinaryOp,
    width: IntegerType,
    pub(super) evidence: OnceLock<(ExpressionConsumption, ExpressionCost)>,
}

impl IntegerPair {
    pub(super) fn compile(routine: &Routine) -> Option<Box<Self>> {
        let root = routine.node(routine.root().ok()?).ok()?;
        let ExpressionType::Integer(width) = root.ty else {
            return None;
        };
        let Op::Binary(
            operator @ (BinaryOp::Add
            | BinaryOp::Subtract
            | BinaryOp::Multiply
            | BinaryOp::Divide
            | BinaryOp::Remainder),
        ) = root.op
        else {
            return None;
        };
        let &[a, b] = root.children.as_ref() else {
            return None;
        };
        Some(Box::new(Self {
            left: Path::direct(routine, a)?,
            right: Path::direct(routine, b)?,
            operator,
            width,
            evidence: OnceLock::new(),
        }))
    }

    pub(super) fn evaluate(
        &self,
        compiled: &Compiled,
        inputs: &ExpressionInputs,
    ) -> Option<ExpressionValue> {
        // Every slot must pass the ordinary binding check before use.
        if compiled.slots.len() != 1 + usize::from(self.left.slot != self.right.slot)
            || !compiled.declarations.same_declarations(inputs.schema())
        {
            return None;
        }
        let a = self.left.read(compiled, inputs)?;
        let b = self.right.read(compiled, inputs)?;
        integer::arithmetic(self.operator, self.width, a, b)
            .ok()
            .map(ExpressionValue::integer)
    }
}
