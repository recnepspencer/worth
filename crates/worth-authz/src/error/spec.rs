//! The authorization refusal facts. Every row is final and marked able to
//! reveal what the principal may not see: a missing right, a protection or
//! a quorum names the grant, branch or rule it was decided on.

use worth_id::{ErrorSpec, RefusalKind};

use super::Error;

const fn row(
    code: &'static str,
    kind: RefusalKind,
    http_status: u16,
    fix_hint: &'static str,
) -> ErrorSpec {
    ErrorSpec {
        code,
        kind,
        retryable: false,
        s8_oracle_safe: false,
        http_status,
        fix_hint,
    }
}

impl Error {
    /// The stable facts of this refusal: its code, its kind, whether a
    /// retry can succeed, its S8 posture, its HTTP status and a fix hint.
    #[rustfmt::skip]
    pub const fn spec(&self) -> ErrorSpec {
        use RefusalKind::{Approval, Authz, Internal, Protection, Unavailable, Validation};
        match self {
            Self::TraversalBudgetExceeded { .. } => row("AUTHZ_TRAVERSAL_BUDGET_EXCEEDED", Unavailable, 503, "Flatten the group or inheritance chain, or raise the policy's traversal budget."),
            Self::UnknownEdge { .. } => row("AUTHZ_UNKNOWN_EDGE", Internal, 500, "Rebuild the closure; a delta removed an edge it never held."),
            Self::EdgeOverflow { .. } => row("AUTHZ_EDGE_OVERFLOW", Internal, 500, "Rebuild the closure; an edge is held more often than it can count."),
            Self::AudienceMismatch { .. } => row("AUTHZ_AUDIENCE_MISMATCH", Internal, 500, "Build the head fence from the same principal's access."),
            Self::FieldCountMismatch { .. } => row("AUTHZ_FIELD_COUNT_MISMATCH", Validation, 422, "Write exactly the fields the row's shape declares."),
            Self::UnsealedSecretField { .. } => row("AUTHZ_UNSEALED_SECRET_FIELD", Validation, 422, "Seal the value before writing it to a secret field."),
            Self::SecretOutsideSecretField { .. } => row("AUTHZ_SECRET_OUTSIDE_SECRET_FIELD", Validation, 422, "Write a sealed secret only to a field declared secret."),
            Self::SecretFieldNotIndexable => row("AUTHZ_SECRET_FIELD_NOT_INDEXABLE", Validation, 422, "Index a field that is not secret."),
            Self::FilterNotBoolean => row("AUTHZ_FILTER_NOT_BOOLEAN", Validation, 422, "Give the row filter a predicate that yields a boolean."),
            Self::FilterOperandUnbound { .. } => row("AUTHZ_FILTER_OPERAND_UNBOUND", Validation, 422, "Bind every filter operand to a field."),
            Self::FilterOperandKind { .. } => row("AUTHZ_FILTER_OPERAND_KIND", Validation, 422, "Bind the operand to a field of the kind its predicate takes."),
            Self::Expression(_) => row("AUTHZ_EXPRESSION", Validation, 422, "Fix the filter expression the message names."),
            Self::NotSummable { .. } => row("AUTHZ_NOT_SUMMABLE", Validation, 422, "Sum an integer field."),
            Self::AggregateOverflow { .. } => row("AUTHZ_AGGREGATE_OVERFLOW", Validation, 422, "Narrow the rows summed, or sum a wider field."),
            Self::CursorOrderMismatch => row("AUTHZ_CURSOR_ORDER_MISMATCH", Validation, 400, "Restart paging with the order the cursor was issued for."),
            Self::ZeroLimit => row("AUTHZ_ZERO_LIMIT", Validation, 400, "Ask for at least one row."),
            Self::PrincipalInactive { .. } => row("AUTHZ_PRINCIPAL_INACTIVE", Authz, 403, "Act as an active principal."),
            Self::MissingRight { .. } => row("AUTHZ_MISSING_RIGHT", Authz, 403, "Ask an owner for the grant this operation needs."),
            Self::RowsOutOfReach { .. } => row("AUTHZ_ROWS_OUT_OF_REACH", Authz, 403, "Ask an owner for the right on every row the operation touches."),
            Self::DelegationBroken { .. } => row("AUTHZ_DELEGATION_BROKEN", Authz, 403, "Re-grant the delegated right from a grant that still holds."),
            Self::FreshAuthRefused { .. } => row("AUTHZ_FRESH_AUTH_REFUSED", Authz, 401, "Present a fresh step-up proof that answers the challenge."),
            Self::DirectWriteForbidden { .. } => row("AUTHZ_DIRECT_WRITE_FORBIDDEN", Protection, 403, "Write on a fork and merge it into the protected branch."),
            Self::DeleteForbidden { .. } => row("AUTHZ_DELETE_FORBIDDEN", Protection, 403, "Lift the branch's delete protection first."),
            Self::MergeAsSourceForbidden { .. } => row("AUTHZ_MERGE_AS_SOURCE_FORBIDDEN", Protection, 403, "Merge from a branch whose protection lets it be a source."),
            Self::MergeIntoForbidden { .. } => row("AUTHZ_MERGE_INTO_FORBIDDEN", Protection, 403, "Merge into a branch whose protection admits merges."),
            Self::BranchFromForbidden { .. } => row("AUTHZ_BRANCH_FROM_FORBIDDEN", Protection, 403, "Fork from a branch whose protection admits forks."),
            Self::ApproverRequired { .. } => row("AUTHZ_APPROVER_REQUIRED", Approval, 403, "Have a distinct approver approve the merge plan first."),
            Self::ActorNotDistinct { .. } => row("AUTHZ_ACTOR_NOT_DISTINCT", Approval, 403, "Have a principal other than the recorded actor approve."),
            Self::RecordedActorMissing { .. } => row("AUTHZ_RECORDED_ACTOR_MISSING", Approval, 403, "Record the actor of what is approved before approving it."),
            Self::QuorumUnmet { .. } => row("AUTHZ_QUORUM_UNMET", Approval, 403, "Gather the approvals the rule's quorum demands, then merge again."),
            Self::AuthorsUnknown { .. } => row("AUTHZ_AUTHORS_UNKNOWN", Approval, 403, "Merge commits that record their authors, or a quorum that needs none."),
            Self::ApproverRepeated { .. } => row("AUTHZ_APPROVER_REPEATED", Approval, 422, "Name each approver once."),
            Self::CorpusStore(never) => match *never {},
        }
    }
}
