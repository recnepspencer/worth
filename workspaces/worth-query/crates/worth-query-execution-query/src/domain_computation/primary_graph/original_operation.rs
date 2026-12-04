//! Installed original operation custody on Query's existing obligation history.
use worth_foundational::facade::ProgramSupportObligationIdentity;
use worth_query_execution_contracts::facade::WorthQueryProgramPublicationAccess;
use worth_query_execution_runtime::facade::{
    basis::WorthQueryProductBranch,
    ports::{ProductBranchInternalPort as _, ProductRuntimeInternalPort as _},
};
use worth_query_installation::facade::ApplicationSchema;
use {
    super::query_obligations::*,
    worth_query_execution_contracts::facade::WorthQueryAdvancementDenial,
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

#[derive(Debug)]
pub enum WorthQueryOriginalOperationDenial {
    OwnershipMaterialUnavailable,
    Principal(worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionDenial),
    Scope(super::WorthQueryEntityResolutionDenial),
    QueryAdmission(super::WorthQueryApplicationQueryAdmissionDenial),
    QueryExecution(super::WorthQueryApplicationOneShotDenial),
    StaleIncarnation,
    ForeignHome,
    Execution(WorthQueryAdvancementDenial),
    Obligation(QueryObligationDenial),
}

/// The live incarnation is process-local; only identity is used for cold lookup.
#[derive(Debug)]
pub struct WorthQueryOriginalOperationOwner {
    identity: ProgramSupportObligationIdentity,
    branch: worth_runtime_world::facade::ProductBranchIncarnation,
    execution_claim: std::sync::Arc<()>,
}

impl WorthQueryOriginalOperationOwner {
    pub fn from_retained_obligation(
        _: &WorthQueryProgramPublicationAccess,
        branch: WorthQueryProductBranch,
        identity: ProgramSupportObligationIdentity,
    ) -> Self {
        Self {
            identity,
            branch: branch.occurrence(),
            execution_claim: std::sync::Arc::new(()),
        }
    }

    /// Cold lookup material carries no claim of the live executing owner.
    pub fn lookup_handle(&self) -> Self {
        Self {
            identity: self.identity,
            branch: self.branch,
            execution_claim: std::sync::Arc::new(()),
        }
    }

    pub fn is_on_branch(&self, branch: WorthQueryProductBranch) -> bool {
        self.branch == branch.occurrence()
    }

    pub fn identity(&self) -> ProgramSupportObligationIdentity {
        self.identity
    }
}

impl<S: ApplicationSchema> super::WorthQueryPrimaryGraphApplicationRuntime<S> {
    fn original_history(
        &self,
    ) -> Result<
        &super::query_obligations::history::QueryObligationHistory,
        WorthQueryOriginalOperationDenial,
    > {
        self.installed_program_support()
            .map(|support| support.lifecycle())
            .ok_or(WorthQueryOriginalOperationDenial::OwnershipMaterialUnavailable)
    }

    pub fn original_operation_requires_record(
        &self,
        _: &WorthQueryProgramPublicationAccess,
    ) -> bool {
        self.runtime.product_runtime.is_directory_home()
    }

    pub fn admit_original_operation_retention(
        &self,
        owner: Option<&WorthQueryOriginalOperationOwner>,
        access: &WorthQueryProgramPublicationAccess,
    ) -> Result<(), WorthQueryOriginalOperationDenial> {
        match owner {
            Some(owner) => self.admit_original_operation_owner(owner, access),
            None if self.original_operation_requires_record(access) => {
                Err(WorthQueryOriginalOperationDenial::OwnershipMaterialUnavailable)
            }
            None => Ok(()),
        }
    }

    pub fn admit_original_operation_owner(
        &self,
        owner: &WorthQueryOriginalOperationOwner,
        _: &WorthQueryProgramPublicationAccess,
    ) -> Result<(), WorthQueryOriginalOperationDenial> {
        use WorthQueryOriginalOperationDenial as D;
        self.runtime
            .product_runtime
            .owner_ref()
            .owner_identity()
            .admit_incarnation(owner.branch.owner_identity())
            .map_err(|cause| match cause {
                worth_proof::HomeIncarnationDenial::StaleIncarnation => D::StaleIncarnation,
                worth_proof::HomeIncarnationDenial::ForeignHome => D::ForeignHome,
            })
    }

    pub fn claim_original_recovery_in_advancement(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        access: &WorthQueryProgramPublicationAccess,
        owner: &WorthQueryOriginalOperationOwner,
    ) -> Result<(), WorthQueryOriginalOperationDenial> {
        use WorthQueryOriginalOperationDenial as D;
        self.admit_original_operation_owner(owner, access)?;
        let request = phase
            .checked_execution_request_for(self.product_runtime())
            .map_err(D::Execution)?;
        self.original_history()?
            .claim_original_recovery(&request, owner.identity, &owner.execution_claim)
            .map_err(D::Obligation)
    }

    pub fn progress_original_operation_in_advancement(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        access: &WorthQueryProgramPublicationAccess,
        owner: &WorthQueryOriginalOperationOwner,
        expected: QueryOriginalOperationPosition,
        position: Option<QueryOriginalOperationPosition>,
    ) -> Result<(), WorthQueryOriginalOperationDenial> {
        use WorthQueryOriginalOperationDenial as D;
        self.admit_original_operation_owner(owner, access)?;
        let request = phase
            .checked_execution_request_for(self.product_runtime())
            .map_err(D::Execution)?;
        let record = match position {
            Some(position) => QueryOriginalOperationRecord::Advance {
                identity: owner.identity,
                position,
            },
            None => QueryOriginalOperationRecord::Discharge {
                identity: owner.identity,
            },
        };
        self.original_history()?
            .progress_original_operation(&request, record, expected, &owner.execution_claim)
            .map_err(D::Obligation)
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryOriginalOperationDenial, "query.original_operation", "The original operation could not be accessed.",
    match {
        Self::Principal(cause) => (from cause),
        Self::Scope(cause) => (from cause),
        Self::QueryAdmission(cause) => (from cause),
        Self::QueryExecution(cause) => (from cause),
        Self::Execution(cause) => (from cause),
        Self::OwnershipMaterialUnavailable | Self::Obligation(_) => (Unavailable),
        Self::StaleIncarnation => (Conflict, Retry(RetryHint::AfterBasisAdvance)),
        Self::ForeignHome => (Authorization),
    }
);

use worth_execution::report::{Disposition::Retry, RetryHint};
