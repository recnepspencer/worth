//! What a boolean expression requires of single operands. An expression
//! holds only where every conjunct at its root does, so a conjunct that
//! compares one operand with a literal bounds every input it admits. A host
//! may look inputs up by such a bound, then still evaluate the whole.

use crate::admitted::AdmittedExpression;
use crate::program::{Literal, Op, ProgramNode};
use crate::syntax::{BinaryOp, UnaryOp};
use crate::width::u32_to_usize;

/// How a bounded operand compares with its literal, the operand first.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BoundComparison {
    Equal,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}

/// The literal a conjunct compares an operand with.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BoundLiteral {
    Bool(bool),
    Integer(i128),
    String(Box<str>),
    Bytes(Box<[u8]>),
}

/// One conjunct comparing one operand with a literal.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OperandBound<'a> {
    operand: &'a str,
    comparison: BoundComparison,
    literal: BoundLiteral,
}

impl<'a> OperandBound<'a> {
    pub fn operand(&self) -> &'a str {
        self.operand
    }

    pub fn comparison(&self) -> BoundComparison {
        self.comparison
    }

    pub fn literal(&self) -> &BoundLiteral {
        &self.literal
    }
}

impl AdmittedExpression {
    /// The operand bounds among the conjuncts at the root, in authored
    /// order. A bare boolean operand or its negation is an equality.
    /// Conjuncts of any other form are left out, so the bounds are
    /// necessary for the expression to hold and never sufficient.
    pub fn operand_bounds(&self) -> Vec<OperandBound<'_>> {
        let nodes = self.program().nodes();
        let node = |at: u32| nodes.get(u32_to_usize(at));
        let mut bounds = Vec::new();
        let mut open: Vec<&ProgramNode> = nodes.last().into_iter().collect();
        while let Some(at) = open.pop() {
            if at.op == Op::Binary(BinaryOp::And) {
                open.extend(at.children.iter().rev().filter_map(|child| node(*child)));
                continue;
            }
            let children: Vec<_> = at.children.iter().filter_map(|c| node(*c)).collect();
            let found = match (&at.op, children.as_slice()) {
                (Op::Operand(slot), []) => {
                    Some((*slot, BoundComparison::Equal, BoundLiteral::Bool(true)))
                }
                (Op::Unary(UnaryOp::Not), [inner]) => slot_of(inner)
                    .map(|slot| (slot, BoundComparison::Equal, BoundLiteral::Bool(false))),
                (Op::Binary(op), [left, right]) => {
                    compared(*op).and_then(|comparison| match (slot_of(left), slot_of(right)) {
                        (Some(slot), None) => Some((slot, comparison, literal_of(right)?)),
                        (None, Some(slot)) => Some((slot, mirrored(comparison), literal_of(left)?)),
                        _ => None,
                    })
                }
                _ => None,
            };
            bounds.extend(found.and_then(|(slot, comparison, literal)| {
                let (operand, _) = self.slots().nth(u32_to_usize(slot))?;
                Some(OperandBound {
                    operand,
                    comparison,
                    literal,
                })
            }));
        }
        bounds
    }
}

fn slot_of(node: &ProgramNode) -> Option<u32> {
    if let Op::Operand(slot) = node.op {
        Some(slot)
    } else {
        None
    }
}

fn literal_of(node: &ProgramNode) -> Option<BoundLiteral> {
    let Op::Literal(literal) = &node.op else {
        return None;
    };
    Some(match literal {
        Literal::Bool(value) => BoundLiteral::Bool(*value),
        Literal::Integer(value) => BoundLiteral::Integer(*value),
        Literal::String(value) => BoundLiteral::String(value.clone()),
        Literal::Bytes(value) => BoundLiteral::Bytes(value.clone()),
        // Without an ordered key no index looks the value up.
        Literal::Float32(_)
        | Literal::Float64(_)
        | Literal::Decimal(_)
        | Literal::Enum(_)
        | Literal::Quantity(_)
        | Literal::Bits(_)
        | Literal::Logic4 { .. }
        | Literal::None => return None,
    })
}

fn compared(op: BinaryOp) -> Option<BoundComparison> {
    match op {
        BinaryOp::Equal => Some(BoundComparison::Equal),
        BinaryOp::Less => Some(BoundComparison::Less),
        BinaryOp::LessEqual => Some(BoundComparison::LessEqual),
        BinaryOp::Greater => Some(BoundComparison::Greater),
        BinaryOp::GreaterEqual => Some(BoundComparison::GreaterEqual),
        BinaryOp::NotEqual
        | BinaryOp::And
        | BinaryOp::Or
        | BinaryOp::Coalesce
        | BinaryOp::Multiply
        | BinaryOp::Divide
        | BinaryOp::Remainder
        | BinaryOp::Add
        | BinaryOp::Subtract => None,
    }
}

/// The same comparison with its sides exchanged.
fn mirrored(comparison: BoundComparison) -> BoundComparison {
    match comparison {
        BoundComparison::Equal => BoundComparison::Equal,
        BoundComparison::Less => BoundComparison::Greater,
        BoundComparison::LessEqual => BoundComparison::GreaterEqual,
        BoundComparison::Greater => BoundComparison::Less,
        BoundComparison::GreaterEqual => BoundComparison::LessEqual,
    }
}
