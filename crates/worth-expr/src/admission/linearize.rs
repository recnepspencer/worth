//! Canonical linearization: checked nodes become one post-order program with
//! canonical operand slots and function-closure indices, then the expanded
//! instruction count and call depth are checked before anything is flattened.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::error::{Error, ExpressionResult, Resource};
use crate::functions::InstalledExpressionFunction;
use crate::profile::check_limit;
use crate::program::{ExpressionProgram, Op, ProgramNode};
use crate::types::ExpressionType;
use crate::width::{u32_to_usize, usize_to_u64};

use super::{AdmissionContext, CheckedProgram, Checker, Scope};

pub(super) fn finish(checker: Checker<'_>, root: u32) -> ExpressionResult<CheckedProgram> {
    let Checker {
        context,
        scope,
        meter,
        nodes,
        operands,
        functions,
        ..
    } = checker;
    let (slot_of, slots) = slot_mapping(context, scope, &operands)?;
    let mut closure: Vec<(usize, &Arc<InstalledExpressionFunction>)> =
        functions.into_iter().collect();
    closure.sort_by(|(_, a), (_, b)| a.callee_identity().cmp(&b.callee_identity()));
    let call_of: BTreeMap<usize, (u32, &Arc<InstalledExpressionFunction>)> = closure
        .iter()
        .zip(0_u32..)
        .map(|(&(index, callee), rank)| (index, (rank, callee)))
        .collect();

    let order = post_order(&nodes, root)?;
    let mut renumbered = vec![u32::MAX; nodes.len()];
    let mut pending: Vec<Option<ProgramNode>> = nodes.into_iter().map(Some).collect();
    let mut linear = Vec::with_capacity(order.len());
    let (mut expanded, mut call_depth, mut bit_width) = (0_u64, 0_u32, 0_u32);
    let profile = context.profile;
    for old in order {
        let mut node = pending
            .get_mut(old)
            .and_then(Option::take)
            .ok_or_else(|| Error::invariant("checked nodes form a tree"))?;
        node.children = node
            .children
            .iter()
            .map(|child| {
                renumbered
                    .get(u32_to_usize(*child))
                    .copied()
                    .ok_or_else(|| Error::invariant("a child precedes its parent"))
            })
            .collect::<ExpressionResult<_>>()?;
        match &mut node.op {
            Op::Operand(index) => *index = rank_of(&slot_of, u32_to_usize(*index))?,
            Op::Call(index) => {
                let (rank, callee) = call_of
                    .get(&u32_to_usize(*index))
                    .copied()
                    .ok_or_else(|| Error::invariant("every callee is in the closure"))?;
                expanded = expanded.saturating_add(callee.expanded_instructions());
                call_depth = call_depth.max(callee.call_depth() + 1);
                bit_width = bit_width.max(callee.bit_width());
                *index = rank;
            }
            Op::Literal(_)
            | Op::Local(_)
            | Op::Field(_)
            | Op::Unary(_)
            | Op::Binary(_)
            | Op::Conditional
            | Op::Let
            | Op::Comprehension(_)
            | Op::Builtin(_)
            | Op::List
            | Op::Map
            | Op::Record => {}
        }
        bit_width = bit_width.max(context.schema.widest_bus(&node.ty));
        // Checked nodes have 32-bit indices, and linear nodes are a subset.
        let new_index = u32::try_from(linear.len())
            .map_err(|_| Error::invariant("node indices fit in 32 bits"))?;
        let slot = renumbered
            .get_mut(old)
            .ok_or_else(|| Error::invariant("checked nodes form a tree"))?;
        *slot = new_index;
        linear.push(node);
    }
    expanded = expanded.saturating_add(usize_to_u64(linear.len()));
    check_limit(profile, Resource::ExpandedInstructions, expanded)?;
    check_limit(profile, Resource::CallDepth, u64::from(call_depth))?;
    check_limit(profile, Resource::BitWidth, u64::from(bit_width))?;
    Ok(CheckedProgram {
        program: ExpressionProgram::new(linear)?,
        slots,
        closure: closure
            .into_iter()
            .map(|(_, callee)| Arc::clone(callee))
            .collect(),
        work: meter.used(),
        expanded_instructions: expanded,
        call_depth,
        bit_width,
    })
}

/// Each used operand or parameter index with its slot rank, and the slots.
type SlotMapping = (BTreeMap<usize, u32>, Vec<(Box<str>, ExpressionType)>);

/// Operand slots are the used operands in canonical schema order; parameter
/// slots are every parameter in declared order.
fn slot_mapping(
    context: &AdmissionContext<'_>,
    scope: Scope<'_>,
    operands: &BTreeSet<usize>,
) -> ExpressionResult<SlotMapping> {
    match scope {
        Scope::Operands => {
            let slots = operands
                .iter()
                .map(|index| {
                    let (name, ty) = context.schema.operand_at(*index).ok_or_else(|| {
                        Error::invariant("a used operand index addresses a schema operand")
                    })?;
                    Ok((Box::from(name), ty.clone()))
                })
                .collect::<ExpressionResult<_>>()?;
            Ok((ranks(operands.iter().copied()), slots))
        }
        Scope::Parameters(parameters) => Ok((ranks(0..parameters.len()), parameters.to_vec())),
    }
}

/// Maps each value to its rank in iteration order.
fn ranks(values: impl Iterator<Item = usize>) -> BTreeMap<usize, u32> {
    values.zip(0_u32..).collect()
}

/// The slot rank of a used operand or parameter index.
fn rank_of(slot_of: &BTreeMap<usize, u32>, index: usize) -> ExpressionResult<u32> {
    slot_of
        .get(&index)
        .copied()
        .ok_or_else(|| Error::invariant("every read operand has a slot"))
}

/// Children in evaluation order, each before its parent; the root is last.
fn post_order(nodes: &[ProgramNode], root: u32) -> ExpressionResult<Vec<usize>> {
    let mut order = Vec::with_capacity(nodes.len());
    let mut stack = vec![(u32_to_usize(root), 0_usize)];
    while let Some(top) = stack.last_mut() {
        let (node, next) = *top;
        let child = nodes
            .get(node)
            .ok_or_else(|| Error::invariant("a child index addresses a checked node"))?
            .children
            .get(next)
            .copied();
        match child {
            Some(child) => {
                top.1 += 1;
                stack.push((u32_to_usize(child), 0));
            }
            None => {
                order.push(node);
                stack.pop();
            }
        }
    }
    Ok(order)
}
