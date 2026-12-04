//! Installed original operation custody on Query's existing obligation history.
use super::application_installation::WorthQueryProgramApplicationRuntime;
use crate::basis::{WorthQueryProductBranch, WorthQueryProductBranchLease};
use crate::publication_boundary::WorthQueryProgramPublicationAccess;
use worth_foundational::facade::{
    DurableProductBranchIncarnation, ProgramSupportObligationIdentity,
};
use worth_query_installation::facade::ApplicationSchema;
use {
    super::query_obligations::*,
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

pub use worth_query_execution_query::facade::domain_computation::primary_graph::original_operation::{
    WorthQueryOriginalOperationDenial, WorthQueryOriginalOperationOwner,
};

pub use worth_query_execution_lineage::facade::domain_computation::primary_graph::query_obligations::history::local_operation::QueryLocalOperationHold;

impl<S: ApplicationSchema, P> WorthQueryProgramApplicationRuntime<S, P> {
    pub fn retain_local_operation_in_advancement(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        _: &WorthQueryProgramPublicationAccess,
        branch: WorthQueryProductBranch,
    ) -> Result<QueryLocalOperationHold, WorthQueryOriginalOperationDenial> {
        let selected = self
            .runtime()
            .on_branch(branch)
            .select(phase)
            .map_err(|_| WorthQueryOriginalOperationDenial::OwnershipMaterialUnavailable)?;
        self.original_history()?
            .retain_local_operation(selected.product().lifecycle_incarnation())
            .ok_or(WorthQueryOriginalOperationDenial::OwnershipMaterialUnavailable)
    }

    fn original_history(
        &self,
    ) -> Result<
        &super::query_obligations::history::QueryObligationHistory,
        WorthQueryOriginalOperationDenial,
    > {
        self.runtime()
            .installed_program_support()
            .map(|support| support.lifecycle())
            .ok_or(WorthQueryOriginalOperationDenial::OwnershipMaterialUnavailable)
    }

    pub fn retain_original_operation_in_advancement(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        access: &WorthQueryProgramPublicationAccess,
        product: &WorthQueryProductBranchLease,
        data: QueryOriginalOperationData,
    ) -> Result<
        (
            WorthQueryOriginalOperationOwner,
            Option<QueryObligationDenial>,
        ),
        WorthQueryOriginalOperationDenial,
    > {
        use WorthQueryOriginalOperationDenial as D;
        if data.revision != *self.installed_program().revision().as_bytes()
            || data.program != self.installed_program().identity().as_str()
        {
            return Err(D::OwnershipMaterialUnavailable);
        }
        let request = phase
            .checked_execution_request_for(self.runtime().product_runtime())
            .map_err(D::Execution)?;
        let branch = durable_branch(product.lifecycle_incarnation())?;
        if data.branch != product.branch_identity().name().as_str() {
            return Err(D::OwnershipMaterialUnavailable);
        }
        let (identity, pending) = self
            .original_history()?
            .retain_original_operation(&request, data, branch)
            .map_err(D::Obligation)?;
        Ok((
            WorthQueryOriginalOperationOwner::from_retained_obligation(
                access,
                product.product_branch(),
                identity,
            ),
            pending,
        ))
    }

    pub fn withdraw_no_effect_original_operation_in_advancement(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        access: &WorthQueryProgramPublicationAccess,
        identity: ProgramSupportObligationIdentity,
        branch: WorthQueryProductBranch,
    ) -> Result<bool, WorthQueryOriginalOperationDenial> {
        use WorthQueryOriginalOperationDenial as D;
        self.readmit_original_operation_in_advancement(phase, access, identity, branch)?;
        let request = phase
            .checked_execution_request_for(self.runtime().product_runtime())
            .map_err(D::Execution)?;
        self.original_history()?
            .withdraw_no_effect_original_operation(&request, identity)
            .map_err(D::Obligation)
    }

    pub fn readmit_original_operation_in_advancement(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        access: &WorthQueryProgramPublicationAccess,
        identity: ProgramSupportObligationIdentity,
        branch: WorthQueryProductBranch,
    ) -> Result<
        (
            WorthQueryOriginalOperationOwner,
            QueryOriginalOperationObligation,
        ),
        WorthQueryOriginalOperationDenial,
    > {
        use WorthQueryOriginalOperationDenial as D;
        let request = phase
            .checked_execution_request_for(self.runtime().product_runtime())
            .map_err(D::Execution)?;
        let observed = super::home_environments::home_branch_observation(self.runtime(), branch)
            .map_err(|_| D::OwnershipMaterialUnavailable)?;
        let recorded = durable_branch(observed.lifecycle_incarnation())?;
        let row = self
            .original_history()?
            .original_operation(&request, identity, recorded)
            .map_err(|cause| match cause {
                QueryObligationDenial::UnknownObligation => D::OwnershipMaterialUnavailable,
                QueryObligationDenial::ForeignHome => D::ForeignHome,
                cause => D::Obligation(cause),
            })?;
        if row.data.revision != *self.installed_program().revision().as_bytes()
            || row.data.program != self.installed_program().identity().as_str()
        {
            return Err(D::OwnershipMaterialUnavailable);
        }
        Ok((
            WorthQueryOriginalOperationOwner::from_retained_obligation(access, branch, identity),
            row,
        ))
    }
}

fn durable_branch(
    branch: worth_runtime_world::facade::ProductBranchIncarnation,
) -> Result<DurableProductBranchIncarnation, WorthQueryOriginalOperationDenial> {
    let owner = branch
        .owner_identity()
        .durable()
        .ok_or(WorthQueryOriginalOperationDenial::OwnershipMaterialUnavailable)?;
    Ok(DurableProductBranchIncarnation::from_recorded(
        owner,
        branch.ordinal(),
    ))
}
