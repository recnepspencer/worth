//! Releasing the World custody held by an unpublished branch adoption.
use crate::domain_computation::execution_runtime::product_world::OwnerCleanupRetirements;

use worth_query_installation::facade::ApplicationSchema;

use super::{BranchAdoption, Recovery, RecoveryRelease, RecoveryReleaseFailure};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::WorthQueryProductUnpublishedRecoveryReleaseFailure;
use worth_query_execution_runtime::facade::WorthQueryProductUnpublishedRecoveryReleaseDenial;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub(in crate::domain_computation::primary_graph::product_operation::program_adoption) fn release_branch_adoption_custody(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        retirements: &mut OwnerCleanupRetirements,
        recovery: Recovery<BranchAdoption>,
        minimum_age_ticks: u64,
    ) -> Result<RecoveryRelease<BranchAdoption>, RecoveryReleaseFailure<BranchAdoption>> {
        let attempt = match recovery.state.inspect() {
            Ok(effects) => {
                let actual = effects.attempt_identity();
                actual.owner_identity().durable().map(|owner| worth_foundational::facade::DurableCompositePublicationAttemptIdentity::from_recorded(owner,actual.ordinal()))
            }
            Err(cause) => {
                return Err(RecoveryReleaseFailure::Recovery {
                    denial: WorthQueryProductUnpublishedRecoveryReleaseDenial::World(cause),
                    recovery,
                })
            }
        };
        let Recovery {
            operation,
            state: product,
        } = recovery;
        let cleanup = match self.release_product_recovery_in_request(
            execution,
            product,
            minimum_age_ticks,
            retirements,
        ) {
            Ok(receipt) => Ok(receipt),
            Err(WorthQueryProductUnpublishedRecoveryReleaseFailure::Recovery(failure)) => {
                return Err(RecoveryReleaseFailure::Recovery {
                    denial: failure.denial(),
                    recovery: Recovery::new(operation, failure.into_recovery()),
                });
            }
            Err(WorthQueryProductUnpublishedRecoveryReleaseFailure::OwnerCleanup(failure)) => {
                Err(failure)
            }
        };
        if let Some(attempt) = attempt
            && let Err(cause) = self
                .installed_program_support()
                .expect("adoption support")
                .lifecycle()
                .release_branch_adoption(execution, attempt)
        {
            return Err(RecoveryReleaseFailure::ObligationDischargePending {
                context: (),
                cause,
                cleanup,
            });
        }
        cleanup
            .map(RecoveryRelease::new)
            .map_err(|failure| RecoveryReleaseFailure::OwnerCleanup {
                context: (),
                failure,
            })
    }

    pub fn release_branch_adoption_recovery(
        &self,
        recovery: Recovery<BranchAdoption>,
        minimum_age_ticks: u64,
    ) -> Result<RecoveryRelease<BranchAdoption>, RecoveryReleaseFailure<BranchAdoption>> {
        let mut retirements = OwnerCleanupRetirements::default();
        let host = worth_execution::SerialRequest::from_memory(
            worth_execution::SerialMemoryBudget::new(None),
            worth_execution::CancellationToken::new(),
            None,
        );
        self.release_branch_adoption_custody(
            &worth_execution::ExecutionRequest::serial(&host),
            &mut retirements,
            recovery,
            minimum_age_ticks,
        )
    }
}
