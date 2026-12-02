//! Request inputs and operation markers for rooted delegation, revocation,
//! and governed emergency elevation.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::{OperationCreates, OperationLinks},
    worth_query_operation, worth_query_operation_reads, worth_query_structured_value_binding,
};

use super::schema::*;

pub const ACTION_EDIT: u64 = 1;
pub const ACTION_DELEGATE: u64 = 2;
pub const ACTION_REVOKE: u64 = 3;
pub const ACTION_EMERG: u64 = 4;
pub const ACTION_REQ_ELEV: u64 = 5;
pub const ACTION_APPROVE_ELEV: u64 = 6;
pub const ACTION_CLOSE_ELEV: u64 = 7;
pub const ACTION_COMPLETE_REVIEW: u64 = 8;

pub const PURPOSE_WORK: u64 = 1;
pub const STATUS_ACTIVE: u64 = 1;
pub const STATUS_REVOKED: u64 = 0;

pub const ELEV_REQUESTED: u64 = 1;
pub const ELEV_APPROVED: u64 = 2;
pub const ELEV_EXPIRED: u64 = 3;
pub const ELEV_REVOKED: u64 = 4;
pub const REVIEW_KIND_ELEV: u64 = 1;
pub const REVIEW_REQUIRED: u64 = 1;
pub const REVIEW_COMPLETED: u64 = 2;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DocInput {
    pub doc: String,
    pub folder: String,
    pub elevation: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DelegateDocInput {
    pub doc: String,
    pub folder: String,
    pub parent_grant: String,
    pub grantee_user_id: u64,
    pub child_key: String,
    pub child_grant_id: String,
    pub workflow: String,
    pub valid_from: u64,
    pub valid_until: u64,
    pub remaining: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RevokeDocInput {
    pub doc: String,
    pub folder: String,
    pub target_grant: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReqElevInput {
    pub doc: String,
    pub folder: String,
    pub grant: String,
    pub elevation_key: String,
    pub elevation_id: String,
    pub review_key: String,
    pub review_id: String,
    pub reason: String,
    pub duration_secs: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApproveElevInput {
    pub doc: String,
    pub folder: String,
    pub elevation_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CloseElevInput {
    pub doc: String,
    pub folder: String,
    pub elevation_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CompleteReviewInput {
    pub doc: String,
    pub folder: String,
    pub elevation_id: String,
    pub review_id: String,
}

worth_query_structured_value_binding!(pub DocInputBinding for DocInput {
    identity: "rebac.rooted.doc-input.v1"
});
worth_query_structured_value_binding!(pub DelegateDocInputBinding for DelegateDocInput {
    identity: "rebac.rooted.delegate-input.v1"
});
worth_query_structured_value_binding!(pub RevokeDocInputBinding for RevokeDocInput {
    identity: "rebac.rooted.revoke-input.v1"
});
worth_query_structured_value_binding!(pub ReqElevInputBinding for ReqElevInput {
    identity: "rebac.rooted.req-elev-input.v1"
});
worth_query_structured_value_binding!(pub ApproveElevInputBinding for ApproveElevInput {
    identity: "rebac.rooted.approve-elev-input.v1"
});
worth_query_structured_value_binding!(pub CloseElevInputBinding for CloseElevInput {
    identity: "rebac.rooted.close-elev-input.v1"
});
worth_query_structured_value_binding!(pub CompleteReviewInputBinding for CompleteReviewInput {
    identity: "rebac.rooted.complete-review-input.v1"
});

worth_query_operation!(pub EditDocOp for RootedSchema, input DocInputBinding);
worth_query_operation!(pub DelegateDocOp for RootedSchema, input DelegateDocInputBinding);
worth_query_operation!(pub RevokeDocOp for RootedSchema, input RevokeDocInputBinding);
worth_query_operation!(pub EmergDocOp for RootedSchema, input DocInputBinding);
worth_query_operation!(pub ReqElevOp for RootedSchema, input ReqElevInputBinding);
worth_query_operation!(pub ApproveElevOp for RootedSchema, input ApproveElevInputBinding);
worth_query_operation!(pub RevokeElevOp for RootedSchema, input CloseElevInputBinding);
worth_query_operation!(pub CompleteReviewOp for RootedSchema, input CompleteReviewInputBinding);

worth_query_operation_reads!(RevokeDocOp => [GrantFolder]);
worth_query_operation_reads!(ApproveElevOp => [
    ElevationRequester, ElevationApprover, ElevationGrant, ElevationDoc,
    ElevationReview, ReviewDoc, Reviewer
]);

impl OperationCreates<DelegateDocOp> for Grant {}
impl OperationLinks<DelegateDocOp> for GrantParent {}
impl OperationLinks<DelegateDocOp> for GrantGrantor {}
impl OperationLinks<DelegateDocOp> for GrantHolder {}
impl OperationLinks<DelegateDocOp> for GrantFolder {}
impl OperationCreates<ReqElevOp> for Elevation {}
impl OperationCreates<ReqElevOp> for Review {}
impl OperationLinks<ReqElevOp> for ElevationRequester {}
impl OperationLinks<ReqElevOp> for ElevationGrant {}
impl OperationLinks<ReqElevOp> for ElevationDoc {}
impl OperationLinks<ReqElevOp> for ElevationReview {}
impl OperationLinks<ReqElevOp> for ReviewDoc {}
impl OperationLinks<ApproveElevOp> for ElevationApprover {}
impl OperationLinks<CompleteReviewOp> for Reviewer {}
