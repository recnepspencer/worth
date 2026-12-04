//! Exact continuation of World unpublished transport completion effects.
use crate::domain_computation::execution_runtime::product_world::publication_denial::{
    WorthQueryProductPublicationDenial as PublicationDenial,
    WorthQueryProductPublicationOutcome as PublicationOutcome,
};
use crate::domain_computation::execution_runtime::product_world::ProductPublicationBindingPrimaryExt;
use crate::domain_computation::primary_graph::application_contribution::advancement_denial;
use worth_query_execution_lineage::facade::ports::ProductUnpublishedApplicationInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeBranchLifecycleInternalPort as _;

use std::sync::Arc;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_installation::facade::ApplicationSchema;

use crate::domain_computation::execution_runtime::product_world::OwnerCleanupRetirements;
use crate::domain_computation::execution_runtime::product_world::WorthQueryReservedProductPublicationReceipt;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::{
    WorthQueryProductUnpublishedApplication, WorthQueryProductUnpublishedRecovery,
    WorthQueryProductUnpublishedRecoveryReleaseFailure,
};
use {
    super::{
        InstalledTransportCompletion, PerformedInstalledTransportCompletion, RecoveryProgress,
        RecoveryRelease,
    },
    worth_query_execution_lineage::facade::transport_dispatch_outcome::InstalledTransportPendingReason,
};

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn finish_recovery_release(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        release: RecoveryRelease,
        retirements: &mut OwnerCleanupRetirements,
    ) -> Result<(), RecoveryRelease> {
        match release {
            RecoveryRelease::World(recovery) => self
                .release_product_recovery_in_request(execution, recovery, 0, retirements)
                .map(|_| ())
                .map_err(|failure| match failure {
                    WorthQueryProductUnpublishedRecoveryReleaseFailure::Recovery(failed) => {
                        RecoveryRelease::World(failed.into_recovery())
                    }
                    WorthQueryProductUnpublishedRecoveryReleaseFailure::OwnerCleanup(failed) => {
                        RecoveryRelease::Cleanup(failed.into_cleanup())
                    }
                }),
            RecoveryRelease::Cleanup(cleanup) => cleanup
                .retry_in_request_with_retirements(execution, retirements)
                .map(|_| ())
                .map_err(|failed| RecoveryRelease::Cleanup(failed.into_cleanup())),
        }
    }

    pub fn continue_transport_recovery(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,

        evidence: Arc<InstalledTransportCompletion>,
        prior: WorthQueryProductUnpublishedRecovery,
        request: &WorthQueryRequestScope,
        retirements: &mut OwnerCleanupRetirements,
    ) -> RecoveryProgress {
        use worth_query_execution_lineage::facade::transport_dispatch_outcome::InstalledTransportPendingReason as Pending;
        let publication_execution =
            match execution_request_for(phase, &self.runtime.product_runtime) {
                Ok(execution) => execution,
                Err(cause) => {
                    return RecoveryProgress::Pending(
                        prior,
                        None,
                        Pending::ExecutionRequest(cause.into()),
                    )
                }
            };
        let owner = evidence.committed();
        let incarnation = owner.committed_product_publication().product_incarnation();
        let lane = self
            .runtime
            .primary_provider
            .application_branch_commit_lane_for_occurrence(incarnation);

        let _coordination = lane.enter();
        let binding = match self
            .admit_installed_transport_completion_binding(&publication_execution, owner)
        {
            Ok(binding) => binding,
            Err(_) => {
                return RecoveryProgress::Pending(prior, None, Pending::ProductRecoveryRequired)
            }
        };
        let _publication_permit = match self.reserve_installed_transport_publication(&binding) {
            Ok(permit) => permit,
            Err(_) => {
                return RecoveryProgress::Pending(prior, None, Pending::PublicationAtCapacity)
            }
        };
        let needs_settlement = match prior.inspect() {
            Ok(unpublished) => unpublished.relational_requires_settlement(),
            Err(_) => {
                return RecoveryProgress::Pending(prior, None, Pending::ProductRecoveryRequired)
            }
        };
        if needs_settlement && prior.continue_owner_settlement().is_err() {
            return RecoveryProgress::Pending(prior, None, Pending::ProductRecoveryRequired);
        }
        let unpublished = match prior.inspect() {
            Ok(unpublished) => unpublished,
            Err(_) => {
                return RecoveryProgress::Pending(prior, None, Pending::ProductRecoveryRequired)
            }
        };
        let lease = match self
            .runtime
            .product_runtime
            .admit_product_occurrence(incarnation)
        {
            Ok(lease) => lease,
            Err(_) => {
                return RecoveryProgress::Pending(prior, None, Pending::ProductRecoveryRequired)
            }
        };
        let publication = lease.publication_binding();
        if unpublished.expected_product() != publication.observation() {
            drop(unpublished);
            drop(publication);
            drop(lease);
            return match self.finish_recovery_release(
                &publication_execution,
                RecoveryRelease::World(prior),
                retirements,
            ) {
                Ok(()) => RecoveryProgress::StaleReleased,
                Err(failed) => RecoveryProgress::StalePending(failed),
            };
        }
        let prepared = match publication.prepare_settled_relational_adoption(&unpublished, request)
        {
            Ok(prepared) => prepared,
            Err(PublicationDenial::ClockMismatch) => {
                return RecoveryProgress::Pending(
                    prior,
                    None,
                    Pending::ExecutionRequest(worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::Resource(crate::domain_computation::primary_graph::WorthQueryManagedComputationResourceDenial::ForeignAdmissionClock)),
                )
            },
Err(PublicationDenial::Stopped(stop)) => {
                return RecoveryProgress::Pending(
                    prior,
                    None,
                    Pending::ExecutionRequest(advancement_denial(stop)),
                )
            }
            Err(PublicationDenial::Refused(_)) => {
                return RecoveryProgress::Pending(prior, None, Pending::ProductRecoveryRequired)
            }
        };
        let receipt = WorthQueryReservedProductPublicationReceipt::new(
            publication.root_identity(),
            prepared.unpublished_recovery_handle(),
            false,
            false,
            false,
        );
        let world_recovery = publication.recovery();
        drop(unpublished);
        let outcome = prepared.execute(publication_execution);
        drop(publication);
        drop(lease);
        match outcome {
            Ok(PublicationOutcome::Performed(performed)) => {
                let terminal = PerformedInstalledTransportCompletion::new(
                    evidence,
                    binding,
                    incarnation,
                    receipt.fill(performed.consume(), None),
                );
                let release = self
                    .finish_recovery_release(
                        &publication_execution,
                        RecoveryRelease::World(prior),
                        retirements,
                    )
                    .err();
                RecoveryProgress::Performed(terminal, release)
            }
            Err(PublicationDenial::ClockMismatch) => RecoveryProgress::Pending(
                prior,
                None,
                Pending::ExecutionRequest(worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::Resource(crate::domain_computation::primary_graph::WorthQueryManagedComputationResourceDenial::ForeignAdmissionClock)),
            ),
Err(PublicationDenial::Stopped(stop)) => RecoveryProgress::Pending(
                prior,
                None,
                Pending::ExecutionRequest(advancement_denial(stop)),
            ),
            Err(PublicationDenial::Refused(_)) => {
                RecoveryProgress::Pending(prior, None, Pending::ProductRecoveryRequired)
            }
            Ok(PublicationOutcome::ProductUnpublished(effects)) => {
                let next = WorthQueryProductUnpublishedApplication::from_effects(
                    effects,
                    world_recovery,
                    self.runtime
                        .primary_provider
                        .unpublished_idempotency_disposition(),
                )
                .into_recovery();
                let release = self
                    .finish_recovery_release(
                        &publication_execution,
                        RecoveryRelease::World(prior),
                        retirements,
                    )
                    .err();
                RecoveryProgress::Pending(next, release, Pending::ProductRecoveryRequired)
            }
        }
    }
}
