//! Every way authorization and disclosure refuse.

use std::convert::Infallible;

use worth_id::{BranchId, EntityId};
use worth_value::ValueKind;

use crate::facts::{Ability, GrantTarget};
use crate::governance::RuleId;
use crate::reauth::FreshAuthRefusal;
use crate::rebac::DelegationFault;

mod display;
mod spec;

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
    /// A row filter's predicate does not produce a boolean.
    FilterNotBoolean,
    /// A filter operand is bound to no field.
    FilterOperandUnbound {
        operand: String,
    },
    /// A filter operand reads a value kind its predicate cannot take.
    FilterOperandKind {
        operand: String,
        kind: ValueKind,
    },
    /// Binding or evaluating a filter's expression failed: the evaluator's
    /// refusal, rendered.
    Expression(String),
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
    /// Separation of duty: the acting principal is the actor recorded on
    /// what it acts on, such as an approver approving its own merge.
    ActorNotDistinct {
        principal: EntityId,
    },
    /// Separation of duty needs a recorded actor to compare with, and none
    /// was recorded; a missing actor never passes.
    RecordedActorMissing {
        acting: EntityId,
    },
    /// A delegated grant's parent chain is broken at `parent`; the grant
    /// holds no rights.
    DelegationBroken {
        grant: EntityId,
        parent: EntityId,
        fault: DelegationFault,
    },
    /// Grant `grant` on `target` is absent, a deny, outside its window,
    /// bound to another purpose or held by another subject.
    GrantWithdrawn {
        grant: EntityId,
        target: GrantTarget,
    },
    /// A fresh-authentication proof does not satisfy the challenge.
    FreshAuthRefused {
        refusal: FreshAuthRefusal,
    },
    DeleteForbidden {
        branch: BranchId,
    },
    /// The source branch of a merge never merges into another branch.
    MergeAsSourceForbidden {
        branch: BranchId,
    },
    /// The target branch of a merge admits no merge into it.
    MergeIntoForbidden {
        branch: BranchId,
    },
    BranchFromForbidden {
        branch: BranchId,
    },
    /// A required quorum has too few eligible approvers.
    QuorumUnmet {
        branch: BranchId,
        rule: RuleId,
    },
    /// A quorum requires distinct authors and some authors are unknown.
    AuthorsUnknown {
        branch: BranchId,
    },
    /// One approver is named twice; each principal approves once.
    ApproverRepeated {
        approver: EntityId,
    },
}

/// Either an authorization refusal or a failure from a corpus node store `E`.
/// Splitting the store failure out avoids variant-by-variant copying across
/// store error types.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StoreFault<E = Infallible> {
    /// An authorization or disclosure refusal; the store did not fail.
    Domain(Error),
    /// Reading or writing a corpus tree failed in its node store. The corpus
    /// is as it was before the call.
    Storage(E),
}

impl<E> From<Error> for StoreFault<E> {
    fn from(error: Error) -> Self {
        Self::Domain(error)
    }
}

impl From<StoreFault<Infallible>> for Error {
    fn from(fault: StoreFault<Infallible>) -> Self {
        match fault {
            StoreFault::Domain(error) => error,
            StoreFault::Storage(never) => match never {},
        }
    }
}
