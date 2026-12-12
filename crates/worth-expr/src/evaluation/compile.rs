//! Lowering admitted meaning into an immutable evaluation plan: one routine
//! per distinct program, literals converted once, static costs precomputed,
//! and calls resolved to routine indices. Shared function bodies lower once,
//! however many callers reach them.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::admitted::AdmittedExpression;
use crate::error::ExpressionResult;
use crate::functions::InstalledExpressionFunction;
use crate::identity::ExpressionProgramIdentity;
use crate::profile::ExpressionProfile;
use crate::program::{ExpressionProgram, Literal, Op, ProgramNode};
use crate::types::{ExpressionSchema, ExpressionType};
use crate::width::u32_to_usize;

use super::cost::static_cost;
use super::invariant::Established;
use super::value::{ExpressionValue, Repr};

#[derive(Debug)]
pub(super) struct Routine {
    pub(super) program: ExpressionProgram,
    /// Each literal node's value; `None` for other nodes.
    literals: Box<[Option<ExpressionValue>]>,
    /// Extra work each node charges before it runs.
    costs: Box<[u64]>,
    /// Routine index of each closure entry.
    calls: Box<[usize]>,
}

impl Routine {
    /// The last node in post-order.
    pub(super) fn root(&self) -> ExpressionResult<u32> {
        let last = self.program.nodes().len().checked_sub(1);
        last.and_then(|last| u32::try_from(last).ok())
            .established("a routine's root has a u32 node index")
    }

    pub(super) fn node(&self, node: u32) -> ExpressionResult<&ProgramNode> {
        let nodes = self.program.nodes();
        nodes
            .get(u32_to_usize(node))
            .established("plan node indices address their routine")
    }

    /// The value compilation converted for literal `node`.
    pub(super) fn literal(&self, node: u32) -> ExpressionResult<&ExpressionValue> {
        self.literals
            .get(u32_to_usize(node))
            .and_then(Option::as_ref)
            .established("literal nodes are converted at compile")
    }

    pub(super) fn cost(&self, node: u32) -> ExpressionResult<u64> {
        self.costs
            .get(u32_to_usize(node))
            .copied()
            .established("every node has a static cost")
    }

    /// The routine index of closure entry `callee`.
    pub(super) fn call(&self, callee: u32) -> ExpressionResult<usize> {
        self.calls
            .get(u32_to_usize(callee))
            .copied()
            .established("call sites index their closure")
    }
}

/// An immutable, discardable plan. Routine 0 is the expression itself.
#[derive(Debug)]
pub(super) struct Compiled {
    pub(super) expression: Routine,
    pub(super) pair: Option<Box<super::pair::IntegerPair>>,
    /// Routines `1..`, one per distinct installed function reached.
    functions: Box<[Routine]>,
    pub(super) slots: Box<[(Box<str>, ExpressionType)]>,
    pub(super) declarations: ExpressionSchema,
    pub(super) profile: ExpressionProfile,
    pub(super) identity: ExpressionProgramIdentity,
}

impl Compiled {
    pub(super) fn routine(&self, index: usize) -> ExpressionResult<&Routine> {
        match index.checked_sub(1) {
            None => Ok(&self.expression),
            Some(function) => self
                .functions
                .get(function)
                .established("call targets index the plan's routines"),
        }
    }
}

/// Assigns routine indices to functions in first-reached order, keyed by
/// identity: equal identity is equal meaning, closure included, so one
/// routine serves every function that shares it.
#[derive(Default)]
struct Functions {
    index: BTreeMap<ExpressionProgramIdentity, usize>,
    order: Vec<Arc<InstalledExpressionFunction>>,
}

impl Functions {
    fn calls<'a>(
        &mut self,
        closure: impl Iterator<Item = &'a Arc<InstalledExpressionFunction>>,
    ) -> Box<[usize]> {
        closure
            .map(|function| {
                let next = self.order.len() + 1;
                *self.index.entry(*function.identity()).or_insert_with(|| {
                    self.order.push(function.clone());
                    next
                })
            })
            .collect()
    }
}

pub(super) fn compile(admitted: &AdmittedExpression) -> Compiled {
    let mut functions = Functions::default();
    let calls = functions.calls(admitted.functions());
    let expression = routine(admitted.program(), calls);
    let mut lowered = Vec::new();
    while let Some(function) = functions.order.get(lowered.len()).cloned() {
        let calls = functions.calls(function.functions());
        lowered.push(routine(function.program(), calls));
    }
    Compiled {
        pair: super::pair::IntegerPair::compile(&expression),
        expression,
        functions: lowered.into_boxed_slice(),
        slots: admitted
            .slots()
            .map(|(name, ty)| (Box::from(name), ty.clone()))
            .collect(),
        declarations: admitted.declarations().clone(),
        profile: *admitted.profile(),
        identity: *admitted.identity(),
    }
}

fn routine(program: &ExpressionProgram, calls: Box<[usize]>) -> Routine {
    let nodes = program.nodes();
    Routine {
        literals: nodes
            .iter()
            .map(|node| {
                let Op::Literal(value) = &node.op else {
                    return None;
                };
                literal(value, &node.ty)
            })
            .collect(),
        costs: nodes
            .iter()
            .map(|node| static_cost(program, node))
            .collect(),
        calls,
        program: program.clone(),
    }
}

/// A bus literal's width; admission gives bus literals bus types.
fn width(ty: &ExpressionType) -> Option<u32> {
    let (ExpressionType::Bits(width) | ExpressionType::Logic4(width)) = ty else {
        return None;
    };
    Some(*width)
}

/// The literal's value; `None` leaves a bus literal without a bus type
/// unconverted, which evaluation denies if it reaches it.
fn literal(literal: &Literal, ty: &ExpressionType) -> Option<ExpressionValue> {
    Some(ExpressionValue(match literal {
        Literal::Bool(value) => Repr::Bool(*value),
        Literal::Integer(value) => Repr::Integer(*value),
        Literal::Float32(bits) => Repr::Float32(*bits),
        Literal::Float64(bits) => Repr::Float64(*bits),
        Literal::Decimal(decimal) => Repr::Decimal(*decimal),
        Literal::String(text) => Repr::String(Arc::from(&**text)),
        Literal::Bytes(bytes) => Repr::Bytes(Arc::from(&**bytes)),
        Literal::Enum(index) => Repr::Enum(*index),
        Literal::Quantity(bits) => Repr::Quantity(*bits),
        Literal::Bits(limbs) => Repr::Bits {
            width: width(ty)?,
            limbs: Arc::from(&**limbs),
        },
        Literal::Logic4 { value, unknown } => Repr::Logic4 {
            width: width(ty)?,
            value: Arc::from(&**value),
            unknown: Arc::from(&**unknown),
        },
        Literal::None => Repr::None,
    }))
}
