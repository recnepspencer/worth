//! Capability request projections of the rooted court's inputs: each names
//! its document, folder context and, for elevation, its elevation and review.
use std::time::Duration;

use worth_query_decl::facade::application_capability::*;

use super::inputs::*;
use super::schema::*;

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
        application_capability_selector(FolderRow::COL.folder_id, folder)?,
    );
    if let Some(elev_id) = elevation_slot {
        ctx = ctx.entity(
            ElevationSlot::reference(),
            application_capability_selector(ElevationRow::COL.elevation_id, elev_id)?,
        );
    }
    if let Some(rev_id) = review_slot {
        ctx = ctx.entity(
            ReviewSlot::reference(),
            application_capability_selector(ReviewRow::COL.review_id, rev_id)?,
        );
    }
    let mut proj = ApplicationCapabilityRequestProjection::new(
        application_capability_selector(DocumentRow::COL.doc_id, doc)?,
        application_capability_request_value(&GrantRow::COL.action, action)?,
        application_capability_request_value(&GrantRow::COL.purpose, PURPOSE_WORK)?,
        ctx,
    );
    if let Some(elev_id) = elevation_request {
        proj = proj.elevation(application_capability_selector(
            ElevationRow::COL.elevation_id,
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
        let err =
            || ApplicationCapabilityDelegationRequestProjectionDenial::input_variant("delegation");
        let target = rooted_projection(&self.doc, &self.folder, ACTION_EDIT, None, None, None)
            .map_err(|_| err())?;
        ApplicationCapabilityDelegationRequestProjection::new(
            target,
            application_capability_selector(GrantRow::COL.grant_id, &*self.parent_grant)
                .map_err(|_| err())?,
            application_capability_selector(UserRow::COL.user_id, self.grantee_user_id)
                .map_err(|_| err())?,
            self.child_key.clone(),
            application_capability_grant_value(GrantRow::COL.grant_id, self.child_grant_id.clone())
                .map_err(|_| err())?,
            application_capability_grant_value(GrantRow::COL.grant_workflow, self.workflow.clone())
                .map_err(|_| err())?,
            application_capability_grant_value(GrantRow::COL.valid_from, self.valid_from)
                .map_err(|_| err())?,
            application_capability_grant_value(GrantRow::COL.valid_until, self.valid_until)
                .map_err(|_| err())?,
            application_capability_grant_value(GrantRow::COL.remaining, self.remaining)
                .map_err(|_| err())?,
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
        let sel = application_capability_selector(GrantRow::COL.grant_id, &*self.target_grant)
            .map_err(|_| {
                ApplicationCapabilityRevocationRequestProjectionDenial::input_variant("grant")
            })?;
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
        let target = rooted_projection(&self.doc, &self.folder, ACTION_EMERG, None, None, None)
            .map_err(|_| err())?;
        ApplicationCapabilityElevationRequestProjection::new(
            target,
            application_capability_selector(GrantRow::COL.grant_id, &*self.grant)
                .map_err(|_| err())?,
            self.elevation_key.clone(),
            application_capability_grant_value(
                ElevationRow::COL.elevation_id,
                self.elevation_id.clone(),
            )
            .map_err(|_| err())?,
            self.review_key.clone(),
            application_capability_grant_value(ReviewRow::COL.review_id, self.review_id.clone())
                .map_err(|_| err())?,
            application_capability_grant_value(ElevationRow::COL.reason, self.reason.clone())
                .map_err(|_| err())?,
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
        rooted_projection(
            &self.doc,
            &self.folder,
            ACTION_APPROVE_ELEV,
            Some(&self.elevation_id),
            None,
            None,
        )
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
        rooted_projection(
            &self.doc,
            &self.folder,
            ACTION_CLOSE_ELEV,
            Some(&self.elevation_id),
            None,
            None,
        )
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
