//! The authorization refusal facts. Every row is final and marked able to
//! reveal what the principal may not see: a missing right, a protection or
//! a quorum names the grant, branch or rule it was decided on.

use worth_id::{ErrorSpec, RefusalKind};

use super::Error;

impl Error {
    /// The stable facts of this refusal: its code, its kind, whether a
    /// retry can succeed, its S8 posture, its HTTP status and a fix hint.
    #[rustfmt::skip]
    pub const fn spec(&self) -> ErrorSpec {
        use RefusalKind::{Approval, Authz, Internal, Protection, Unavailable, Validation};
        match self {
            Self::TraversalBudgetExceeded { .. } => ErrorSpec::new("AUTHZ_TRAVERSAL_BUDGET_EXCEEDED", Unavailable, false, false, 503, "Flatten the group or inheritance chain, or raise the policy's traversal budget."),
            Self::UnknownEdge { .. } => ErrorSpec::new("AUTHZ_UNKNOWN_EDGE", Internal, false, false, 500, "Rebuild the closure; a delta removed an edge it never held."),
            Self::EdgeOverflow { .. } => ErrorSpec::new("AUTHZ_EDGE_OVERFLOW", Internal, false, false, 500, "Rebuild the closure; an edge is held more often than it can count."),
            Self::AudienceMismatch { .. } => ErrorSpec::new("AUTHZ_AUDIENCE_MISMATCH", Internal, false, false, 500, "Build the head fence from the same principal's access."),
            Self::FieldCountMismatch { .. } => ErrorSpec::new("AUTHZ_FIELD_COUNT_MISMATCH", Validation, false, false, 422, "Write exactly the fields the row's shape declares."),
            Self::UnsealedSecretField { .. } => ErrorSpec::new("AUTHZ_UNSEALED_SECRET_FIELD", Validation, false, false, 422, "Seal the value before writing it to a secret field."),
            Self::SecretOutsideSecretField { .. } => ErrorSpec::new("AUTHZ_SECRET_OUTSIDE_SECRET_FIELD", Validation, false, false, 422, "Write a sealed secret only to a field declared secret."),
            Self::SecretFieldNotIndexable => ErrorSpec::new("AUTHZ_SECRET_FIELD_NOT_INDEXABLE", Validation, false, false, 422, "Index a field that is not secret."),
            Self::FilterNotBoolean => ErrorSpec::new("AUTHZ_FILTER_NOT_BOOLEAN", Validation, false, false, 422, "Give the row filter a predicate that yields a boolean."),
            Self::FilterOperandUnbound { .. } => ErrorSpec::new("AUTHZ_FILTER_OPERAND_UNBOUND", Validation, false, false, 422, "Bind every filter operand to a field."),
            Self::FilterOperandKind { .. } => ErrorSpec::new("AUTHZ_FILTER_OPERAND_KIND", Validation, false, false, 422, "Bind the operand to a field of the kind its predicate takes."),
            Self::Expression(_) => ErrorSpec::new("AUTHZ_EXPRESSION", Validation, false, false, 422, "Fix the filter expression the message names."),
            Self::NotSummable { .. } => ErrorSpec::new("AUTHZ_NOT_SUMMABLE", Validation, false, false, 422, "Sum an integer field."),
            Self::AggregateOverflow { .. } => ErrorSpec::new("AUTHZ_AGGREGATE_OVERFLOW", Validation, false, false, 422, "Narrow the rows summed, or sum a wider field."),
            Self::CursorOrderMismatch => ErrorSpec::new("AUTHZ_CURSOR_ORDER_MISMATCH", Validation, false, false, 400, "Restart paging with the order the cursor was issued for."),
            Self::ZeroLimit => ErrorSpec::new("AUTHZ_ZERO_LIMIT", Validation, false, false, 400, "Ask for at least one row."),
            Self::PrincipalInactive { .. } => ErrorSpec::new("AUTHZ_PRINCIPAL_INACTIVE", Authz, false, false, 403, "Act as an active principal."),
            Self::MissingRight { .. } => ErrorSpec::new("AUTHZ_MISSING_RIGHT", Authz, false, false, 403, "Ask an owner for the grant this operation needs."),
            Self::RowsOutOfReach { .. } => ErrorSpec::new("AUTHZ_ROWS_OUT_OF_REACH", Authz, false, false, 403, "Ask an owner for the right on every row the operation touches."),
            Self::DelegationBroken { .. } => ErrorSpec::new("AUTHZ_DELEGATION_BROKEN", Authz, false, false, 403, "Re-grant the delegated right from a grant that still holds."),
            Self::GrantWithdrawn { .. } => ErrorSpec::new("AUTHZ_GRANT_WITHDRAWN", Authz, false, false, 403, "Act on a grant that is installed, live and held for this purpose."),
            Self::FreshAuthRefused { .. } => ErrorSpec::new("AUTHZ_FRESH_AUTH_REFUSED", Authz, false, false, 401, "Present a fresh step-up proof that answers the challenge."),
            Self::DirectWriteForbidden { .. } => ErrorSpec::new("AUTHZ_DIRECT_WRITE_FORBIDDEN", Protection, false, false, 403, "Write on a fork and merge it into the protected branch."),
            Self::DeleteForbidden { .. } => ErrorSpec::new("AUTHZ_DELETE_FORBIDDEN", Protection, false, false, 403, "Lift the branch's delete protection first."),
            Self::MergeAsSourceForbidden { .. } => ErrorSpec::new("AUTHZ_MERGE_AS_SOURCE_FORBIDDEN", Protection, false, false, 403, "Merge from a branch whose protection lets it be a source."),
            Self::MergeIntoForbidden { .. } => ErrorSpec::new("AUTHZ_MERGE_INTO_FORBIDDEN", Protection, false, false, 403, "Merge into a branch whose protection admits merges."),
            Self::BranchFromForbidden { .. } => ErrorSpec::new("AUTHZ_BRANCH_FROM_FORBIDDEN", Protection, false, false, 403, "Fork from a branch whose protection admits forks."),
            Self::ApproverRequired { .. } => ErrorSpec::new("AUTHZ_APPROVER_REQUIRED", Approval, false, false, 403, "Have a distinct approver approve the merge plan first."),
            Self::ActorNotDistinct { .. } => ErrorSpec::new("AUTHZ_ACTOR_NOT_DISTINCT", Approval, false, false, 403, "Have a principal other than the recorded actor approve."),
            Self::RecordedActorMissing { .. } => ErrorSpec::new("AUTHZ_RECORDED_ACTOR_MISSING", Approval, false, false, 403, "Record the actor of what is approved before approving it."),
            Self::QuorumUnmet { .. } => ErrorSpec::new("AUTHZ_QUORUM_UNMET", Approval, false, false, 403, "Collect the required approvals for the current plan."),
            Self::AuthorsUnknown { .. } => ErrorSpec::new("AUTHZ_AUTHORS_UNKNOWN", Approval, false, false, 403, "Use commits with recorded authors for rules requiring distinct authors."),
            Self::ApproverRepeated { .. } => ErrorSpec::new("AUTHZ_APPROVER_REPEATED", Approval, false, false, 422, "Name each approver once."),
            Self::CorpusStore(never) => match *never {},
        }
    }
}
