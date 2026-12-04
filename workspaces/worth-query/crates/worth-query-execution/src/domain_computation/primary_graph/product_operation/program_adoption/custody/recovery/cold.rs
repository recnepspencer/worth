//! Resume the actual original through World, never a new adoption transaction.
use super::*;
use crate::domain_computation::primary_graph::home_original_progression::ContinuedOriginalOutcome as Original;
use worth_query_execution_lineage::facade::ports::ProductUnpublishedRecoveryInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;
impl<Schema: ApplicationSchema> WorthQuerySelectedProductOperation<'_, Schema> {
    pub(super) fn continue_recovered_adoption(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        recovery: Recovery<BranchAdoption>,
    ) -> Result<RecoveryOutcome<BranchAdoption>, RecoveryFailure<BranchAdoption>> {
        let inspected = match recovery.state.inspect() {
            Ok(inspected) => inspected,
            Err(cause) => return Err(failure(BranchAdoptionDenial::Inspection(cause), recovery)),
        };
        let expected = inspected.expected_product();
        let binding = self.product().publication_binding();
        let current = binding.observation();
        if !retry_identity_matches(
            &(expected.branch_identity(), expected.lifecycle_incarnation()),
            &(current.branch_identity(), current.lifecycle_incarnation()),
        ) {
            drop(inspected);
            return Err(failure(RecoveryStage::StaleOccurrence, recovery));
        }
        let actual = inspected.attempt_identity();
        let attempt =
            worth_foundational::facade::DurableCompositePublicationAttemptIdentity::from_recorded(
                actual
                    .owner_identity()
                    .durable()
                    .expect("recovered World has durable owner"),
                actual.ordinal(),
            );
        let branch = expected.branch_identity().clone();
        drop(inspected);
        let result = match recovery
            .state
            .continue_original_in_request_with_cleanup(execution)
        {
            Ok(result) => result,
            Err(cause) => return Err(failure(BranchAdoptionDenial::Inspection(cause), recovery)),
        };
        let (commit, cleanup) = match result {
            Original::Published { commit, cleanup } => (commit, Ok(cleanup)),
            Original::Pending(_) => {
                return Err(failure(BranchAdoptionDenial::RecoveredPending, recovery))
            }
            Original::EvidenceRequired(_) => {
                return Err(failure(
                    BranchAdoptionDenial::RecoveredEvidenceRequired,
                    recovery,
                ))
            }
            Original::Indeterminate(_) => {
                return Err(failure(
                    BranchAdoptionDenial::RecoveredIndeterminate,
                    recovery,
                ))
            }
            Original::Refused { cause, .. } => {
                return Err(failure(
                    BranchAdoptionDenial::RecoveredRefused(cause),
                    recovery,
                ))
            }
        };
        let Recovery {
            operation:
                BranchAdoption {
                    source,
                    target,
                    selected_entity_count,
                    migration,
                    custody,
                    support_custody: _,
                },
            state: product,
        } = recovery;
        let adoption = WorthQueryPerformedBranchAdoption::recovered(
            commit,
            branch,
            source,
            target,
            selected_entity_count,
            migration,
            custody,
        );
        let discharge = self
            .application()
            .installed_program_support()
            .expect("readmitted support")
            .lifecycle()
            .release_branch_adoption(execution, attempt);
        // The published continuation removed the World record and released
        // its Native custody; releasing the record again would only miss.
        drop(product);
        let outcome = RecoveryOutcome::<BranchAdoption>::Performed {
            output: adoption,
            cleanup,
        };
        Ok(match discharge {
            Ok(()) => outcome,
            Err(cause) => RecoveryOutcome::<BranchAdoption>::ObligationDischargePending {
                cause,
                outcome: Box::new(outcome),
            },
        })
    }
}
