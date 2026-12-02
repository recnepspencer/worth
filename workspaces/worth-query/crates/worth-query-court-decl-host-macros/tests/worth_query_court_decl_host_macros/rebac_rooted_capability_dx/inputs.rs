//! Request inputs, operation markers, and capability request projections for
//! rooted delegation, revocation, and governed emergency elevation.
use std::time::Duration;

use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_capability::*,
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

fn rooted_projection(
    doc: &str,
    folder: &str,
    action: u64,
    elevation_slot: Option<&str>,
    review_slot: Option<&str>,
    elevation_request: Option<&str>,
) -> Result<
    ApplicationCapabilityRequestProjection<RootedSchema, Document, FolderContext>,
    ApplicationCapabilityRequestProjectionDenial,
> {
    let mut ctx = ApplicationCapabilityRequestContext::new(FolderContext::reference()).entity(
        FolderSlot::reference(),
        application_capability_selector(FolderFacts::folder_id(), folder)?,
    );
    if let Some(elev_id) = elevation_slot {
        ctx = ctx.entity(
            ElevationSlot::reference(),
            application_capability_selector(ElevationFacts::elevation_id(), elev_id)?,
        );
    }
    if let Some(rev_id) = review_slot {
        ctx = ctx.entity(
            ReviewSlot::reference(),
            application_capability_selector(ReviewFacts::review_id(), rev_id)?,
        );
    }
    let mut proj = ApplicationCapabilityRequestProjection::new(
        application_capability_selector(DocumentFacts::doc_id(), doc)?,
        application_capability_request_value(&GrantFacts::action(), action)?,
        application_capability_request_value(&GrantFacts::purpose(), PURPOSE_WORK)?,
        ctx,
    );
    if let Some(elev_id) = elevation_request {
        proj = proj.elevation(application_capability_selector(
            ElevationFacts::elevation_id(),
            elev_id,
        )?);
    }
    Ok(proj)
}

impl ApplicationCapabilityRequest<RootedSchema, EditDocCapability> for DocInput {
    type Scope = Document;
    type Context = FolderContext;
    fn capability_request(
        &self,
    ) -> Result<
        ApplicationCapabilityRequestProjection<RootedSchema, Document, FolderContext>,
        ApplicationCapabilityRequestProjectionDenial,
    > {
        rooted_projection(&self.doc, &self.folder, ACTION_EDIT, None, None, None)
    }
}

impl ApplicationCapabilityRequest<RootedSchema, EmergDocCapability> for DocInput {
    type Scope = Document;
    type Context = FolderContext;
    fn capability_request(
        &self,
    ) -> Result<
        ApplicationCapabilityRequestProjection<RootedSchema, Document, FolderContext>,
        ApplicationCapabilityRequestProjectionDenial,
    > {
        rooted_projection(
            &self.doc,
            &self.folder,
            ACTION_EMERG,
            None,
            None,
            self.elevation.as_deref(),
        )
    }
}

impl ApplicationCapabilityRequest<RootedSchema, DelegateDocCapability> for DelegateDocInput {
    type Scope = Document;
    type Context = FolderContext;
    fn capability_request(
        &self,
    ) -> Result<
        ApplicationCapabilityRequestProjection<RootedSchema, Document, FolderContext>,
        ApplicationCapabilityRequestProjectionDenial,
    > {
        rooted_projection(&self.doc, &self.folder, ACTION_DELEGATE, None, None, None)
    }
}

impl ApplicationCapabilityDelegationRequest<RootedSchema, EditDocCapability> for DelegateDocInput {
    type Scope = Document;
    type Context = FolderContext;
    fn delegation_request(
        &self,
    ) -> Result<
        ApplicationCapabilityDelegationRequestProjection<RootedSchema, Document, FolderContext>,
        ApplicationCapabilityDelegationRequestProjectionDenial,
    > {
        let err = || ApplicationCapabilityDelegationRequestProjectionDenial::input_variant("delegation");
        let target = rooted_projection(&self.doc, &self.folder, ACTION_EDIT, None, None, None).map_err(|_| err())?;
        ApplicationCapabilityDelegationRequestProjection::new(
            target,
            application_capability_selector(GrantFacts::grant_id(), &*self.parent_grant).map_err(|_| err())?,
            application_capability_selector(UserFacts::user_id(), self.grantee_user_id).map_err(|_| err())?,
            self.child_key.clone(),
            application_capability_grant_value(GrantFacts::grant_id(), self.child_grant_id.clone()).map_err(|_| err())?,
            application_capability_grant_value(GrantFacts::grant_workflow(), self.workflow.clone()).map_err(|_| err())?,
            application_capability_grant_value(GrantFacts::valid_from(), self.valid_from).map_err(|_| err())?,
            application_capability_grant_value(GrantFacts::valid_until(), self.valid_until).map_err(|_| err())?,
            application_capability_grant_value(GrantFacts::remaining(), self.remaining).map_err(|_| err())?,
            [],
        )
    }
}

impl ApplicationCapabilityRequest<RootedSchema, RevokeDocCapability> for RevokeDocInput {
    type Scope = Document;
    type Context = FolderContext;
    fn capability_request(
        &self,
    ) -> Result<
        ApplicationCapabilityRequestProjection<RootedSchema, Document, FolderContext>,
        ApplicationCapabilityRequestProjectionDenial,
    > {
        rooted_projection(&self.doc, &self.folder, ACTION_REVOKE, None, None, None)
    }
}

impl ApplicationCapabilityRevocationRequest<RootedSchema, RevokeDocCapability> for RevokeDocInput {
    fn capability_revocation_target(
        &self,
    ) -> Result<
        ApplicationCapabilityRevocationRequestProjection<RootedSchema>,
        ApplicationCapabilityRevocationRequestProjectionDenial,
    > {
        let sel = application_capability_selector(GrantFacts::grant_id(), &*self.target_grant)
            .map_err(|_| ApplicationCapabilityRevocationRequestProjectionDenial::input_variant("grant"))?;
        Ok(ApplicationCapabilityRevocationRequestProjection::new(sel))
    }
}

impl ApplicationCapabilityRequest<RootedSchema, ReqElevCapability> for ReqElevInput {
    type Scope = Document;
    type Context = FolderContext;
    fn capability_request(
        &self,
    ) -> Result<
        ApplicationCapabilityRequestProjection<RootedSchema, Document, FolderContext>,
        ApplicationCapabilityRequestProjectionDenial,
    > {
        rooted_projection(&self.doc, &self.folder, ACTION_REQ_ELEV, None, None, None)
    }
}

impl ApplicationCapabilityElevationRequest<RootedSchema, ReqElevOp> for ReqElevInput {
    type Scope = Document;
    type Context = FolderContext;
    fn elevation_request(
        &self,
    ) -> Result<
        ApplicationCapabilityElevationRequestProjection<RootedSchema, Document, FolderContext>,
        ApplicationCapabilityElevationRequestProjectionDenial,
    > {
        let err = || ApplicationCapabilityElevationRequestProjectionDenial::input_variant("elev");
        let target = rooted_projection(&self.doc, &self.folder, ACTION_EMERG, None, None, None).map_err(|_| err())?;
        ApplicationCapabilityElevationRequestProjection::new(
            target,
            application_capability_selector(GrantFacts::grant_id(), &*self.grant).map_err(|_| err())?,
            self.elevation_key.clone(),
            application_capability_grant_value(ElevationFacts::elevation_id(), self.elevation_id.clone()).map_err(|_| err())?,
            self.review_key.clone(),
            application_capability_grant_value(ReviewFacts::review_id(), self.review_id.clone()).map_err(|_| err())?,
            application_capability_grant_value(ElevationFacts::reason(), self.reason.clone()).map_err(|_| err())?,
            Duration::from_secs(self.duration_secs),
        )
    }
}

impl ApplicationCapabilityRequest<RootedSchema, ApproveElevCapability> for ApproveElevInput {
    type Scope = Document;
    type Context = FolderContext;
    fn capability_request(
        &self,
    ) -> Result<
        ApplicationCapabilityRequestProjection<RootedSchema, Document, FolderContext>,
        ApplicationCapabilityRequestProjectionDenial,
    > {
        rooted_projection(&self.doc, &self.folder, ACTION_APPROVE_ELEV, Some(&self.elevation_id), None, None)
    }
}

impl ApplicationCapabilityRequest<RootedSchema, RevokeElevCapability> for CloseElevInput {
    type Scope = Document;
    type Context = FolderContext;
    fn capability_request(
        &self,
    ) -> Result<
        ApplicationCapabilityRequestProjection<RootedSchema, Document, FolderContext>,
        ApplicationCapabilityRequestProjectionDenial,
    > {
        rooted_projection(&self.doc, &self.folder, ACTION_CLOSE_ELEV, Some(&self.elevation_id), None, None)
    }
}

impl ApplicationCapabilityRequest<RootedSchema, CompleteReviewCapability> for CompleteReviewInput {
    type Scope = Document;
    type Context = FolderContext;
    fn capability_request(
        &self,
    ) -> Result<
        ApplicationCapabilityRequestProjection<RootedSchema, Document, FolderContext>,
        ApplicationCapabilityRequestProjectionDenial,
    > {
        rooted_projection(
            &self.doc,
            &self.folder,
            ACTION_COMPLETE_REVIEW,
            Some(&self.elevation_id),
            Some(&self.review_id),
            None,
        )
    }
}
