//! How every refusal reads: what failed and how to proceed.

use std::fmt;

use super::{Error, StoreFault};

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
                    "filter operand `{operand}` is bound to no field; bind it in ExpressionFilter::new"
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
            Self::ActorNotDistinct { principal } => write!(
                f,
                "principal {principal:?} is the recorded actor of what it acts on; \
                 separation of duty needs another principal"
            ),
            Self::RecordedActorMissing { acting } => write!(
                f,
                "no actor is recorded to compare {acting:?} with; \
                 record who proposed it before anyone approves it"
            ),
            Self::DelegationBroken {
                grant,
                parent,
                fault,
            } => write!(
                f,
                "grant {grant:?} is delegated through {parent:?}, which cannot stand behind it \
                 ({fault:?}); re-delegate from a live, delegable allow on the same target"
            ),
            Self::GrantWithdrawn { grant, target } => write!(
                f,
                "grant {grant:?} on {target:?} does not stand: absent, a deny, outside its \
                 window, or held by another subject or for another purpose"
            ),
            Self::FreshAuthRefused { refusal } => write!(
                f,
                "the fresh authentication does not satisfy the challenge ({refusal:?}); \
                 authenticate again for this purpose and subject"
            ),
            Self::DeleteForbidden { branch } => write!(
                f,
                "branch {} is protected from deletion; lift forbid_delete first",
                branch.get()
            ),
            Self::MergeAsSourceForbidden { branch } => write!(
                f,
                "branch {} never merges into another branch; copy what is needed instead",
                branch.get()
            ),
            Self::MergeIntoForbidden { branch } => write!(
                f,
                "branch {} admits no merge into it; merge into another branch",
                branch.get()
            ),
            Self::BranchFromForbidden { branch } => write!(
                f,
                "branch {} cannot be forked; fork another branch",
                branch.get()
            ),
            Self::QuorumUnmet { branch, rule } => write!(
                f,
                "approval {rule} of branch {} is short of its quorum among approvers who still \
                 count; collect approvals of this exact plan from active principals who read \
                 every touched row",
                branch.get()
            ),
            Self::AuthorsUnknown { branch } => write!(
                f,
                "the quorum on branch {} requires distinct authors and a commit has no recorded actor",
                branch.get()
            ),
            Self::ApproverRepeated { approver } => write!(
                f,
                "approver {approver:?} is named twice; each principal approves a plan once"
            ),
        }
    }
}

impl std::error::Error for Error {}

impl<E: fmt::Display> fmt::Display for StoreFault<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Domain(error) => error.fmt(f),
            Self::Storage(error) => write!(
                f,
                "a corpus tree failed in its node store: {error}; the corpus is unchanged"
            ),
        }
    }
}

impl<E: fmt::Debug + fmt::Display> std::error::Error for StoreFault<E> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Self::Domain(error) = self {
            return Some(error);
        }
        None
    }
}
