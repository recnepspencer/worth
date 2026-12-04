//! Re-admits the retained adoption facts inside the caller's active advancement.
use super::*;
use crate::domain_computation::execution_runtime::product_world::publication_denial::{
    WorthQueryProductPublicationDenial as PublicationDenial,
    WorthQueryProductPublicationOutcome as PublicationOutcome,
};
use crate::domain_computation::execution_runtime::product_world::OwnerCleanupRetirements;
use crate::domain_computation::execution_runtime::product_world::ProductPublicationBindingPrimaryExt;
use crate::domain_computation::primary_graph::application_contribution::advancement_denial;
use worth_query_execution_lineage::facade::ports::ProductUnpublishedApplicationInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;
impl<Schema: ApplicationSchema> WorthQuerySelectedProductOperation<'_, Schema> {
    pub(in crate::domain_computation::primary_graph::product_operation::program_adoption) fn recover_branch_adoption_in_advancement<
        Operation,
        Input,
        Scope,
    >(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        admission: crate::domain_computation::authorization::WorthQueryAdmittedApplicationOperation<
            Schema,
            Operation,
            Input,
            Scope,
        >,
        recovery: Recovery<BranchAdoption>,
        request: &WorthQueryRequestScope,
    ) -> Result<RecoveryOutcome<BranchAdoption>, RecoveryFailure<BranchAdoption>> {
        let mut retirements = OwnerCleanupRetirements::default();
        if let Err(cause) = admission.validate_current_authority() {
            return Err(failure(BranchAdoptionDenial::Authorization(super::super::super::authorization::WorthQueryProgramAdoptionAuthorizationDenial::Authorization(cause)), recovery));
        }
        let inspected = match recovery.state.inspect() {
            Ok(inspected) => inspected,
            Err(denial) => return Err(failure(BranchAdoptionDenial::Inspection(denial), recovery)),
        };
        if inspected.is_recovered() {
            drop(inspected);
            return self.continue_recovered_adoption(execution, recovery);
        }
        if !retry_identity_matches(
            inspected.expected_product(),
            self.product().publication_binding().observation(),
        ) {
            drop(inspected);
            return Err(failure(RecoveryStage::StaleOccurrence, recovery));
        }
        let needs_settlement = inspected.relational_requires_settlement();
        drop(inspected);
        if needs_settlement {
            if let Err(cause) = admission.validate_current_authority() {
                return Err(failure(BranchAdoptionDenial::Authorization(super::super::super::authorization::WorthQueryProgramAdoptionAuthorizationDenial::Authorization(cause)), recovery));
            }

            if let Err(denial) = recovery.state.continue_owner_settlement() {
                return Err(failure(
                    BranchAdoptionDenial::OwnerSettlement(denial),
                    recovery,
                ));
            }
        }
        let unpublished = match recovery.state.inspect() {
            Ok(unpublished) => unpublished,
            Err(denial) => return Err(failure(BranchAdoptionDenial::Inspection(denial), recovery)),
        };
        let prepared = match self
            .product()
            .publication_binding()
            .prepare_settled_relational_adoption(&unpublished, request)
        {
            Ok(prepared) => prepared,
            Err(PublicationDenial::ClockMismatch) => {
                drop(unpublished);
                return Err(failure(
                    RecoveryStage::ExecutionDenied(worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::Resource(crate::domain_computation::primary_graph::WorthQueryManagedComputationResourceDenial::ForeignAdmissionClock)),
                    recovery,
                ));
            }
            Err(PublicationDenial::Stopped(stop)) => {
                drop(unpublished);
                return Err(failure(
                    RecoveryStage::ExecutionDenied(advancement_denial(stop)),
                    recovery,
                ));
            }
            Err(PublicationDenial::Refused(denial)) => {
                drop(unpublished);
                return Err(failure(
                    BranchAdoptionDenial::AdoptionPreparation(denial),
                    recovery,
                ));
            }
        };
        drop(unpublished);
        if let Err(cause) = admission.validate_current_authority() {
            return Err(failure(BranchAdoptionDenial::Authorization(super::super::super::authorization::WorthQueryProgramAdoptionAuthorizationDenial::Authorization(cause)), recovery));
        }
        let binding = self.product().publication_binding().clone();
        let Recovery {
            operation:
                BranchAdoption {
                    source,
                    target,
                    selected_entity_count,
                    migration,
                    custody,
                    support_custody,
                },
            state: product,
        } = recovery;
        match prepared.execute(*execution) {
            Ok(PublicationOutcome::Performed(performed)) => {
                let adoption = WorthQueryPerformedBranchAdoption::new(
                    performed.consume(),
                    source,
                    target,
                    selected_entity_count,
                    migration,
                    custody,
                );
                let cleanup = self.application().release_product_recovery_in_request(
                    execution,
                    product,
                    IMMEDIATE_RECOVERY_RELEASE_AGE_TICKS,
                    &mut retirements,
                );
                Ok(RecoveryOutcome::<BranchAdoption>::Performed { output: adoption, cleanup })
            }
            Err(PublicationDenial::ClockMismatch) => Err(failure(
                RecoveryStage::ExecutionDenied(worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::Resource(crate::domain_computation::primary_graph::WorthQueryManagedComputationResourceDenial::ForeignAdmissionClock)),
                Recovery::new(BranchAdoption {
                    source, target, selected_entity_count, migration, custody, support_custody,
                }, product),
            )),
Err(PublicationDenial::Stopped(stop)) => Err(failure(
                RecoveryStage::ExecutionDenied(advancement_denial(stop)),
                Recovery::new(BranchAdoption {
                    source, target, selected_entity_count, migration, custody, support_custody,
                }, product),
            )),
            Err(PublicationDenial::Refused(no_effect)) => {
                Ok(RecoveryOutcome::<BranchAdoption>::NoEffect {
                    no_effect,
                    recovery: Recovery::new(BranchAdoption {
                    source, target, selected_entity_count, migration, custody, support_custody,
                }, product),
                })
            }
            Ok(PublicationOutcome::ProductUnpublished(effects)) => {
                let next = WorthQueryUnpublishedBranchAdoption::new(
                    source,
                    target,
                    selected_entity_count,
                    migration,
                    custody,
                    effects,
                    binding.recovery(),
                    self.application()
                        .inner.runtime
                        .primary_provider_ref()
                        .unpublished_idempotency_disposition(),
                    support_custody,
                );
                let prior_cleanup = self.application().release_product_recovery_in_request(
                    execution,
                    product,
                    IMMEDIATE_RECOVERY_RELEASE_AGE_TICKS,
                    &mut retirements,
                );
                Ok(
                    RecoveryOutcome::<BranchAdoption>::ProductUnpublished {
                        next,
                        prior_cleanup,
                    },
                )
            }
        }
    }
}

pub fn recovery_execution<'scope>(
    phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<
        'scope,
    >,
    runtime: &crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime,
) -> Result<worth_execution::ExecutionRequest<'scope, 'scope>, RecoveryStage<BranchAdoption>> {
    phase
        .checked_execution_request_for(runtime)
        .map_err(RecoveryStage::ExecutionDenied)
}
