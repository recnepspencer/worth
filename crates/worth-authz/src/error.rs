//! Every way authorization and disclosure refuse.

use std::fmt;

use worth_id::{BranchId, EntityId};
use worth_value::ValueKind;

use crate::facts::{Ability, GrantTarget};

/// Why an authorization, disclosure or governance call refused. Each variant
/// names what failed and how to proceed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    /// A membership or inheritance traversal would expand more entities than
    /// the policy allows; the decision fails closed.
    TraversalBudgetExceeded {
        budget: usize,
    },
    /// A closure delta removes an edge more often than it is present.
    UnknownEdge {
        from: EntityId,
        to: EntityId,
    },
    /// A closure delta would hold an edge more than `u32::MAX` times.
    EdgeOverflow {
        from: EntityId,
        to: EntityId,
    },
    /// A head fence was built from a different principal's access.
    AudienceMismatch {
        selected: EntityId,
        head: EntityId,
    },
    /// A row's values do not match its shape's width.
    FieldCountMismatch {
        expected: usize,
        found: usize,
    },
    /// A field declared secret holds an unsealed value.
    UnsealedSecretField {
        field: usize,
    },
    /// A sealed secret sits in a field not declared secret.
    SecretOutsideSecretField {
        field: usize,
    },
    /// A secret field cannot be text-indexed.
    SecretFieldNotIndexable,
    /// A filter expression does not produce a boolean.
    FilterNotBoolean,
    /// A filter operand is bound to no field.
    FilterOperandUnbound {
        operand: String,
    },
    /// A filter operand reads a value kind the expression language lacks.
    FilterOperandKind {
        operand: String,
        kind: ValueKind,
    },
    /// Binding or evaluating a filter expression failed.
    Expression(Box<worth_expr::Error>),
    /// A sum reads a field holding a non-integer value.
    NotSummable {
        field: usize,
        kind: ValueKind,
    },
    AggregateOverflow {
        field: usize,
    },
    /// A page cursor was issued for a different order.
    CursorOrderMismatch,
    /// A page or ranking asked for no rows.
    ZeroLimit,
    PrincipalInactive {
        principal: EntityId,
    },
    MissingRight {
        principal: EntityId,
        ability: Ability,
        target: GrantTarget,
    },
    /// Some rows an operation touches lack `ability` for the actor.
    RowsOutOfReach {
        ability: Ability,
        branch: BranchId,
        unreachable: usize,
    },
    DirectWriteForbidden {
        branch: BranchId,
    },
    ApproverRequired {
        branch: BranchId,
    },
    ApproverNotDistinct {
        principal: EntityId,
    },
}

impl Error {
    pub(crate) fn expression(error: worth_expr::Error) -> Self {
        Self::Expression(Box::new(error))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TraversalBudgetExceeded { budget } => write!(
                f,
                "authorization traversal exceeded its budget of {budget} entities; \
                 raise RebacPolicy::with_traversal_budget or decide from a ClosureIndex"
            ),
            Self::UnknownEdge { from, to } => write!(
                f,
                "closure delta removes edge {from:?} -> {to:?} more often than it is present"
            ),
            Self::EdgeOverflow { from, to } => {
                write!(
                    f,
                    "edge {from:?} -> {to:?} would be present more than u32::MAX times"
                )
            }
            Self::AudienceMismatch { selected, head } => write!(
                f,
                "head fence for {head:?} cannot govern a read by {selected:?}; \
                 build both accesses for the same principal"
            ),
            Self::FieldCountMismatch { expected, found } => {
                write!(
                    f,
                    "row has {found} values but its shape declares {expected} fields"
                )
            }
            Self::UnsealedSecretField { field } => {
                write!(
                    f,
                    "field {field} is declared secret but holds an unsealed value; seal it first"
                )
            }
            Self::SecretOutsideSecretField { field } => write!(
                f,
                "field {field} holds a sealed secret but is not declared FieldPolicy::Secret"
            ),
            Self::SecretFieldNotIndexable => f.write_str(
                "a secret field cannot be text-indexed; index an open or sensitive field",
            ),
            Self::FilterNotBoolean => f.write_str("a row filter must evaluate to a boolean"),
            Self::FilterOperandUnbound { operand } => {
                write!(
                    f,
                    "filter operand `{operand}` is bound to no field; bind it in RowFilter::new"
                )
            }
            Self::FilterOperandKind { operand, kind } => {
                write!(
                    f,
                    "filter operand `{operand}` reads a {kind:?} value, which filters cannot read"
                )
            }
            Self::Expression(error) => write!(f, "filter expression failed: {error}"),
            Self::NotSummable { field, kind } => {
                write!(
                    f,
                    "field {field} holds {kind:?} values; only integer fields can be summed"
                )
            }
            Self::AggregateOverflow { field } => {
                write!(f, "the sum of field {field} overflows i128")
            }
            Self::CursorOrderMismatch => f.write_str(
                "page cursor was issued for a different order; page with the order that issued it",
            ),
            Self::ZeroLimit => f.write_str("a page or ranking must ask for at least one row"),
            Self::PrincipalInactive { principal } => {
                write!(
                    f,
                    "principal {principal:?} is suspended or unknown and holds no rights"
                )
            }
            Self::MissingRight {
                principal,
                ability,
                target,
            } => write!(
                f,
                "principal {principal:?} lacks {ability} on {target}; grant it first"
            ),
            Self::RowsOutOfReach {
                ability,
                branch,
                unreachable,
            } => write!(
                f,
                "{unreachable} touched rows lack {ability} on branch {} for the actor",
                branch.get()
            ),
            Self::DirectWriteForbidden { branch } => write!(
                f,
                "branch {} forbids direct writes; write on another branch and merge it",
                branch.get()
            ),
            Self::ApproverRequired { branch } => write!(
                f,
                "branch {} requires a distinct approver; name one with MergeRequest::approved_by",
                branch.get()
            ),
            Self::ApproverNotDistinct { principal } => write!(
                f,
                "principal {principal:?} cannot approve its own merge; another principal must"
            ),
        }
    }
}

impl std::error::Error for Error {}
