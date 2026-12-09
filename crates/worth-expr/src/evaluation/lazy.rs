//! Short-circuit operators: `&&` and `||` decide on their left operand and
//! evaluate the right one only when it decides the result; `??` reads only
//! its left operand's presence.

use std::task::Poll;

use crate::error::{Error, ExpressionResult};
use crate::program::Op;
use crate::syntax::BinaryOp;

use super::machine::{Frame, Held, Machine};
use super::paths::{ExpressionReadKind, Origin};

impl Machine {
    /// `&&` and `||` decide on a consumed left operand; `??` reads only its
    /// left operand's presence. A deciding right operand is the result.
    pub(super) fn lazy(&mut self, node: u32) -> ExpressionResult<Poll<()>> {
        let left = self.pop()?;
        let program_node = self.node(node)?;
        let &[left_node, right] = &*program_node.children else {
            return Err(Error::invariant("lazy operators have two operands"));
        };
        let Op::Binary(op) = program_node.op else {
            return Err(Error::invariant("lazy frames belong to lazy operators"));
        };
        let optional_result = program_node.ty == self.node(left_node)?.ty;
        if op == BinaryOp::Coalesce {
            self.runtime.read(&left, ExpressionReadKind::Presence)?;
            match left.value.as_option() {
                Some(Some(inner)) if !optional_result => {
                    let origin = match &left.origin {
                        Origin::Parts(parts) => parts.part(0)?,
                        Origin::Computed | Origin::Path(_) => left.origin.clone(),
                    };
                    self.values.push(Held {
                        value: inner.clone(),
                        origin,
                    });
                }
                Some(Some(_)) => self.values.push(left),
                Some(None) | None => self.frames.push(Frame::Eval(right)),
            }
            return Ok(Poll::Ready(()));
        }
        self.runtime.consume(&left)?;
        let decided = left.value.as_bool() == Some(op == BinaryOp::Or);
        if decided {
            self.values.push(Held::computed(left.value));
        } else {
            self.frames.push(Frame::Eval(right));
        }
        Ok(Poll::Ready(()))
    }
}
