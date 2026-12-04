use crate::basis::WorthQueryProductBranchAdmissionRefusalKind as AdmissionRefusal;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_runtime::facade::ports::ProductBranchInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeBranchLifecycleInternalPort as _;
pub(crate) mod readmission;
mod readmit;
pub use readmit::WorthQueryBranchAdoptionReadmissionDenial;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::application_program::ApplicationProgramRevision;
use worth_query_installation::facade::ApplicationSchema;
use worth_runtime_world::facade::RuntimeWorldRecoveryDenial;

use super::super::super::operation_recovery::{
    advance_retaining, retry_identity_matches, sealed, RecoverableOperation, Recovery,
    RecoveryFailure, RecoveryOutcome, RecoveryRelease, RecoveryReleaseFailure, RecoveryStage,
};
use super::super::publication::{
    WorthQueryPerformedBranchAdoption, WorthQueryUnpublishedBranchAdoption,
};
use crate::domain_computation::execution_runtime::product_world::WorthQueryProductBranchOwnerCleanupReceipt;
use crate::domain_computation::primary_graph::product_operation::WorthQuerySelectedProductOperation;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::WorthQueryProductUnpublishedRecovery;

mod cold;
mod release;

const IMMEDIATE_RECOVERY_RELEASE_AGE_TICKS: u64 = 0;

/// Adopts the carried program revision with the exact retained World record.
pub struct BranchAdoption {
    source: ApplicationProgramRevision,
    target: ApplicationProgramRevision,
    selected_entity_count: usize,
    migration: Option<super::super::preparation::WorthQueryProgramMigrationDescription>,
    custody: super::super::preparation::WorthQueryProgramCustodyDispositionInventory,
    support_custody: crate::domain_computation::primary_graph::program_occurrence::WorthQueryProgramSupportCustody,
}

impl sealed::Sealed for BranchAdoption {
    type Custody = WorthQueryProductUnpublishedRecovery;
}

impl RecoverableOperation for BranchAdoption {
    type Output = WorthQueryPerformedBranchAdoption;
    type Denial = BranchAdoptionDenial;
    type Unpublished = WorthQueryUnpublishedBranchAdoption;
    type Released = WorthQueryProductBranchOwnerCleanupReceipt;
    type ReleaseContext = ();
}

impl Recovery<BranchAdoption> {
    pub(in crate::domain_computation::primary_graph::product_operation::program_adoption) fn from_unpublished_adoption(
        source: ApplicationProgramRevision,
        target: ApplicationProgramRevision,
        selected_entity_count: usize,
        migration: Option<super::super::preparation::WorthQueryProgramMigrationDescription>,
        custody: super::super::preparation::WorthQueryProgramCustodyDispositionInventory,

        product: WorthQueryProductUnpublishedRecovery,
        support_custody: crate::domain_computation::primary_graph::program_occurrence::WorthQueryProgramSupportCustody,
    ) -> Self {
        Self::new(
            BranchAdoption {
                source,
                target,
                selected_entity_count,
                migration,
                custody,
                support_custody,
            },
            product,
        )
    }

    pub(in crate::domain_computation::primary_graph::product_operation::program_adoption) fn support_custody(&self)->&crate::domain_computation::primary_graph::program_occurrence::WorthQueryProgramSupportCustody{
        &self.operation.support_custody
    }

    pub fn source(&self) -> &ApplicationProgramRevision {
        &self.operation.source
    }

    pub fn target(&self) -> &ApplicationProgramRevision {
        &self.operation.target
    }

    pub const fn migration(
        &self,
    ) -> Option<&super::super::preparation::WorthQueryProgramMigrationDescription> {
        self.operation.migration.as_ref()
    }

    pub const fn custody(
        &self,
    ) -> &super::super::preparation::WorthQueryProgramCustodyDispositionInventory {
        &self.operation.custody
    }
}

/// Why continuing a branch adoption recovery stopped. No adoption was
/// published, and the recovery is handed back to continue again.
#[derive(Debug)]
pub enum BranchAdoptionDenial {
    RecoveredPending,
    RecoveredEvidenceRequired,
    RecoveredIndeterminate,
    RecoveredRefused(worth_runtime_world::facade::WorldRecoveredContinuationDenial),
    ObligationPublication(
        crate::domain_computation::primary_graph::query_obligations::QueryObligationDenial,
    ),
    Authorization(super::super::authorization::WorthQueryProgramAdoptionAuthorizationDenial),
    /// Runtime World could not inspect the unpublished owner effects.
    Inspection(RuntimeWorldRecoveryDenial),
    /// Owner settlement of the unpublished effects did not finish.
    OwnerSettlement(RuntimeWorldRecoveryDenial),
    /// Adopting the settled owner effects into the product head could not be
    /// prepared.
    AdoptionPreparation(worth_runtime_world::facade::RuntimeWorldSettledRelationalAdoptionDenial),
}

impl From<BranchAdoptionDenial> for RecoveryStage<BranchAdoption> {
    fn from(denial: BranchAdoptionDenial) -> Self {
        Self::Operation(denial)
    }
}

impl<Schema: ApplicationSchema> WorthQuerySelectedProductOperation<'_, Schema> {
    pub(in crate::domain_computation::primary_graph) fn recover_branch_adoption_authorized_in_advancement(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        recovery: Recovery<BranchAdoption>,
        principal: &worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
    ) -> Result<RecoveryOutcome<BranchAdoption>, RecoveryFailure<BranchAdoption>> {
        let _execution = match phase
            .checked_execution_request_for(self.application().inner.runtime.product_runtime_ref())
        {
            Ok(execution) => execution,
            Err(cause) => return Err(failure(RecoveryStage::ExecutionDenied(cause), recovery)),
        };
        use super::super::authorization::{AdoptionEffect, AdoptionEffectOutcome};
        let target = *recovery.target();
        match self.with_program_adoption(
            phase,
            principal,
            request,
            &target,
            AdoptionEffect::Recover(recovery),
        ) {
            Ok(AdoptionEffectOutcome::Recovered(outcome)) => outcome,
            Err(refusal) => {
                let AdoptionEffect::Recover(recovery) = refusal.effect else {
                    unreachable!("recovery refusal retains the requested native custody")
                };
                Err(failure(
                    BranchAdoptionDenial::Authorization(refusal.cause),
                    recovery,
                ))
            }
            Ok(_) => unreachable!("recovery dispatch preserves the requested effect"),
        }
    }

    pub fn recover_branch_adoption(
        &self,
        recovery: Recovery<BranchAdoption>,
        principal: &worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
    ) -> Result<RecoveryOutcome<BranchAdoption>, RecoveryFailure<BranchAdoption>> {
        advance_retaining(
            self.application(),
            recovery,
            request,
            |phase, recovery| {
                self.recover_branch_adoption_authorized_in_advancement(
                    &phase, recovery, principal, request,
                )
            },
            |cause, recovery| Err(recovery.fail(RecoveryStage::ExecutionDenied(cause))),
        )
    }
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[doc(hidden)]
    pub fn integration_recover_branch_adoption(
        &self,

        branch: crate::basis::WorthQueryProductBranch,
        recovery: Recovery<BranchAdoption>,
        principal: &worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
    ) -> Result<
        Result<RecoveryOutcome<BranchAdoption>, RecoveryFailure<BranchAdoption>>,
        (
            crate::basis::WorthQueryProductBranchAdmissionDenial,
            Recovery<BranchAdoption>,
        ),
    > {
        advance_retaining(
            self,
            recovery,
            request,
            |phase, recovery| {
                let phase_request =
                    match execution_request_for(&phase, self.inner.runtime.product_runtime_ref()) {
                        Ok(request) => request,
                        Err(_) => {
                            return Err((
                                crate::basis::WorthQueryProductBranchAdmissionDenial::Refused(
                                    AdmissionRefusal::ForeignPhase,
                                ),
                                recovery,
                            ))
                        }
                    };
                let execution = &phase_request;

                let product = match self
                    .inner
                    .runtime
                    .product_runtime_ref()
                    .admit_product_occurrence(branch.occurrence())
                {
                    Ok(product) => product,
                    Err(denial) => return Err((denial, recovery)),
                };
                let selected = match self.on_product_for_owner_recovery(execution, product) {
                    Ok(selected) => selected,
                    Err(denial) => return Err((denial, recovery)),
                };
                Ok(selected.recover_branch_adoption_authorized_in_advancement(
                    &phase, recovery, principal, request,
                ))
            },
            |cause, recovery| Ok(Err(recovery.fail(RecoveryStage::ExecutionDenied(cause)))),
        )
    }
}

fn failure(
    denial: impl Into<RecoveryStage<BranchAdoption>>,
    recovery: Recovery<BranchAdoption>,
) -> RecoveryFailure<BranchAdoption> {
    recovery.fail(denial.into())
}
