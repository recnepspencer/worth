//! Pure admission: name resolution, bidirectional typing, literal folding,
//! and canonical linearization of a syntax tree into a typed program.
//!
//! Recursion follows the syntax tree, whose depth is checked against the
//! profile before checking starts, so hostile nesting denies before it can
//! exhaust the native stack.

mod bitwise;
mod calls;
mod casts;
mod collections;
mod constructors;
mod linearize;
mod names;
mod operators;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::error::{Detail, Error, ExpressionResult, Occurrence, Resource};
use super::functions::{ExpressionFunctionCatalog, InstalledExpressionFunction};
use super::profile::{check_limit, AdmissionMeter, ExpressionProfile};
use super::program::{ExpressionProgram, Literal, Op, ProgramNode};
use super::source_map::SourceOrigin;
use super::syntax::{NodeId, SyntaxNode, SyntaxTree};
use super::types::{resolve_type, ExpressionSchema, ExpressionType};
use super::width::{u32_to_usize, usize_to_u64};

/// What names resolve against beyond binders.
#[derive(Clone, Copy)]
pub(crate) enum Scope<'a> {
    /// A top-level expression over the schema's operands.
    Operands,
    /// An installed function body over its declared parameters.
    Parameters(&'a [(Box<str>, ExpressionType)]),
}

pub(crate) struct AdmissionContext<'a> {
    pub(crate) schema: &'a ExpressionSchema,
    pub(crate) catalog: &'a ExpressionFunctionCatalog,
    pub(crate) profile: &'a ExpressionProfile,
}

/// A checked program with its operand slots and direct function closure.
pub(crate) struct CheckedProgram {
    pub(crate) program: ExpressionProgram,
    /// Slot order: canonical operand-name order over used operands, or
    /// declared parameter order for a function body.
    pub(crate) slots: Vec<(Box<str>, ExpressionType)>,
    /// Direct callees in canonical closure order.
    pub(crate) closure: Box<[Arc<InstalledExpressionFunction>]>,
    pub(crate) work: u64,
    /// Own nodes plus every call site's callee expansion.
    pub(crate) expanded_instructions: u64,
    pub(crate) call_depth: u32,
    /// The widest bus any node or callee carries, record fields included.
    pub(crate) bit_width: u32,
}

/// Checks `tree` against `context`; `expected` constrains the result type.
pub(crate) fn check_tree(
    tree: &SyntaxTree,
    context: &AdmissionContext<'_>,
    scope: Scope<'_>,
    expected: Option<&ExpressionType>,
) -> ExpressionResult<CheckedProgram> {
    let Some(root) = tree.root() else {
        return Err(Error::new(Detail::Syntax(
            super::error::SyntaxDenial::UnexpectedEnd {
                expected: "an expression",
            },
        )));
    };
    let profile = context.profile;
    check_limit(profile, Resource::SyntaxNodes, usize_to_u64(tree.len()))?;
    check_limit(profile, Resource::SyntaxDepth, u64::from(tree.depth()))?;
    let mut checker = Checker {
        tree,
        context,
        scope,
        meter: AdmissionMeter::new(profile, Resource::AdmissionWork),
        binders: Vec::new(),
        nodes: Vec::new(),
        operands: BTreeSet::new(),
        functions: BTreeMap::new(),
    };
    let root = checker.check(root, expected)?;
    linearize::finish(checker, root)
}

/// A schema position or binder depth as a 32-bit program index.
fn program_index(index: usize) -> ExpressionResult<u32> {
    u32::try_from(index).map_err(|_| {
        Error::new(Detail::Bounds(
            "programs address at most 2^32 operands, fields, variants, or binders",
        ))
    })
}

pub(super) struct Checker<'a> {
    tree: &'a SyntaxTree,
    context: &'a AdmissionContext<'a>,
    scope: Scope<'a>,
    meter: AdmissionMeter,
    /// Innermost binder last.
    binders: Vec<(Box<str>, ExpressionType)>,
    /// Checked nodes in check order; linearization makes the order canonical.
    nodes: Vec<ProgramNode>,
    /// Schema operand indices, or parameter indices, the program reads.
    operands: BTreeSet<usize>,
    /// The functions the program calls directly, by catalog index.
    functions: BTreeMap<usize, &'a Arc<InstalledExpressionFunction>>,
}

impl<'a> Checker<'a> {
    fn schema(&self) -> &'a ExpressionSchema {
        self.context.schema
    }

    fn occurrence(&self, id: NodeId) -> Occurrence {
        match self.tree.span(id) {
            Some(span) => Occurrence::Source(span),
            None => Occurrence::Node(id.0),
        }
    }

    fn deny(&self, id: NodeId, detail: Detail) -> Error {
        Error::at(detail, self.occurrence(id))
    }

    /// The type of checked node `index`, which `emit` returned.
    fn ty(&self, index: u32) -> ExpressionResult<&ExpressionType> {
        self.nodes
            .get(u32_to_usize(index))
            .map(|node| &node.ty)
            .ok_or_else(|| Error::invariant("a checked node index addresses no node"))
    }

    fn emit(
        &mut self,
        id: NodeId,
        op: Op,
        ty: ExpressionType,
        children: Vec<u32>,
    ) -> ExpressionResult<u32> {
        self.meter.charge(1 + usize_to_u64(children.len()))?;
        // Program nodes address each other with 32-bit indices.
        let index = u32::try_from(self.nodes.len())
            .map_err(|_| Error::resource(Resource::ExpandedInstructions, u64::from(u32::MAX)))?;
        let origin = SourceOrigin::new(self.tree.span(id), id.0);
        self.nodes.push(ProgramNode {
            op,
            ty,
            children: children.into_boxed_slice(),
            origin,
        });
        Ok(index)
    }

    /// Charges a lookup in an indexed table of `entries`: one unit per
    /// binary-search step.
    fn probe(&mut self, entries: usize) -> ExpressionResult<()> {
        self.meter
            .charge(u64::from(usize::BITS - entries.leading_zeros()) + 1)
    }

    fn literal(
        &mut self,
        id: NodeId,
        literal: Literal,
        ty: ExpressionType,
    ) -> ExpressionResult<u32> {
        self.emit(id, Op::Literal(literal), ty, Vec::new())
    }

    /// Checks `id`, denying a result type other than `expected`.
    fn check(&mut self, id: NodeId, expected: Option<&ExpressionType>) -> ExpressionResult<u32> {
        let index = self
            .check_node(id, expected)
            .map_err(|denial| denial.with_occurrence(self.occurrence(id)))?;
        match expected {
            Some(expected) if self.ty(index)? != expected => {
                Err(self.mismatch(id, expected, index))
            }
            _ => Ok(index),
        }
    }

    fn mismatch(&self, id: NodeId, expected: &ExpressionType, found: u32) -> Error {
        match self.ty(found) {
            Ok(found) => self.deny(
                id,
                Detail::TypeMismatch {
                    expected: expected.to_string(),
                    found: found.to_string(),
                },
            ),
            Err(broken) => broken,
        }
    }

    /// Whether `id` can be typed only from an expected type.
    fn needs_expected(&self, id: NodeId) -> ExpressionResult<bool> {
        Ok(match self.tree.node(id)? {
            SyntaxNode::List(items) => items.is_empty(),
            SyntaxNode::Map(entries) => entries.is_empty(),
            SyntaxNode::Conditional {
                then, otherwise, ..
            } => self.needs_expected(*then)? && self.needs_expected(*otherwise)?,
            SyntaxNode::Let { body, .. } => self.needs_expected(*body)?,
            SyntaxNode::Bool(_)
            | SyntaxNode::Integer(_)
            | SyntaxNode::Float(_)
            | SyntaxNode::String(_)
            | SyntaxNode::Name(_)
            | SyntaxNode::Field { .. }
            | SyntaxNode::Comprehension { .. }
            | SyntaxNode::Unary { .. }
            | SyntaxNode::Binary { .. }
            | SyntaxNode::Call { .. }
            | SyntaxNode::None(_)
            | SyntaxNode::Record { .. } => false,
        })
    }

    fn check_node(
        &mut self,
        id: NodeId,
        expected: Option<&ExpressionType>,
    ) -> ExpressionResult<u32> {
        match self.tree.node(id)? {
            SyntaxNode::Bool(value) => {
                self.literal(id, Literal::Bool(*value), ExpressionType::Bool)
            }
            SyntaxNode::Integer(value) => {
                let value = i64::try_from(*value).map_err(|_| {
                    self.deny(id, Detail::InvalidValue("Int64 literal out of range"))
                })?;
                self.literal(id, Literal::Integer(value.into()), ExpressionType::INT64)
            }
            SyntaxNode::Float(decimal) => {
                let value = decimal.to_f64().ok_or_else(|| {
                    self.deny(id, Detail::InvalidValue("float literal is not finite"))
                })?;
                self.literal(
                    id,
                    Literal::Float64(value.to_bits()),
                    ExpressionType::Float64,
                )
            }
            SyntaxNode::String(text) => {
                // Drafts from builders carry no input measure; charge the copy.
                self.meter.charge(usize_to_u64(text.len()))?;
                self.literal(id, Literal::String(text.clone()), ExpressionType::String)
            }
            SyntaxNode::Name(name) => self.name(id, name),
            SyntaxNode::Field { base, field } => self.field(id, *base, field),
            SyntaxNode::Comprehension {
                base,
                kind,
                binder,
                body,
            } => self.comprehension(id, *base, *kind, binder, *body),
            SyntaxNode::Unary { op, operand } => self.unary(id, *op, *operand),
            SyntaxNode::Binary { op, left, right } => self.binary(id, *op, *left, *right),
            SyntaxNode::Conditional {
                condition,
                then,
                otherwise,
            } => self.conditional(id, [*condition, *then, *otherwise], expected),
            SyntaxNode::Let {
                binder,
                value,
                body,
            } => self.let_binding(id, binder, *value, *body, expected),
            SyntaxNode::Call {
                function,
                type_arguments,
                arguments,
            } => self.call(id, function, type_arguments, arguments),
            SyntaxNode::None(syntax) => {
                let inner = resolve_type(self.schema(), syntax, id.0)?;
                self.literal(id, Literal::None, ExpressionType::option(inner))
            }
            SyntaxNode::List(items) => self.list(id, items, expected),
            SyntaxNode::Map(entries) => self.map(id, entries, expected),
            SyntaxNode::Record { type_name, fields } => self.record(id, type_name, fields),
        }
    }
}
