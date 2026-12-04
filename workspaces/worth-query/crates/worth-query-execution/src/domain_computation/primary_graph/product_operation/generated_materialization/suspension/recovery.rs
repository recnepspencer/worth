use crate::domain_computation::execution_runtime::product_world::{
    OwnerCleanupRetirements, ProductPublicationBindingPrimaryExt,
};
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
mod advancement;
use crate::basis::WorthQueryProductBranchAdmissionDenial as Admission;
use crate::domain_computation::execution_runtime::product_world::publication_denial::{
    WorthQueryProductPublicationDenial as PublicationDenial,
    WorthQueryProductPublicationOutcome as PublicationOutcome,
};
use crate::domain_computation::primary_graph::application_contribution::advancement_denial;
use std::sync::Arc;

use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::branch::RelationalMaterializationSuspensionCompletion;

use super::super::{ProducerQualification, WorthQuerySuspendedGeneratedOutput};
use crate::domain_computation::execution_runtime::product_world::WorthQueryProductBranchOwnerCleanup;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationOutputCorrespondence, WorthQueryApplicationProducerBinding,
    WorthQueryApplicationProducerProvider, WorthQueryPrimaryGraphApplicationRuntime,
};
use crate::domain_computation::WorthQueryProductUnpublishedRecovery;

#[path = "recovery/settlement.rs"]
mod settlement;
use settlement::PublishedSuspensionSettlement;

#[path = "recovery/stage.rs"]
mod stage;
pub use stage::WorthQueryGeneratedOutputSuspensionRecoveryStage;

/// Custody of a suspension whose publication moved some owners but not the
/// product head.
///
/// Continue it with `continue_generated_output_suspension_recovery` until it
/// returns the suspended output. It holds the exact custody needed to finish.
#[must_use = "suspension recovery retains exact World and Relational custody"]
pub struct WorthQueryGeneratedOutputSuspensionRecovery {
    state: RecoveryState,
}

enum RecoveryState {
    Unpublished {
        product: crate::domain_computation::WorthQueryProductUnpublishedApplication,
        retry: SuspensionRetry,
    },
    World {
        recovery: WorthQueryProductUnpublishedRecovery,
        retry: SuspensionRetry,
    },
    HandoffWorld {
        old: WorthQueryProductUnpublishedRecovery,
        next: WorthQueryProductUnpublishedRecovery,
        retry: SuspensionRetry,
    },
    HandoffCleanup {
        cleanup: WorthQueryProductBranchOwnerCleanup,
        next: WorthQueryProductUnpublishedRecovery,
        retry: SuspensionRetry,
    },
    PublishedWorld {
        recovery: WorthQueryProductUnpublishedRecovery,
        settlement: PublishedSuspensionSettlement,
    },
    PublishedCleanup {
        cleanup: WorthQueryProductBranchOwnerCleanup,
        settlement: PublishedSuspensionSettlement,
    },
}

impl RecoveryState {
    fn retry(&self) -> &SuspensionRetry {
        match self {
            Self::Unpublished { retry, .. }
            | Self::World { retry, .. }
            | Self::HandoffWorld { retry, .. }
            | Self::HandoffCleanup { retry, .. } => retry,
            Self::PublishedWorld { settlement, .. } | Self::PublishedCleanup { settlement, .. } => {
                &settlement.retry
            }
        }
    }
}

struct SuspensionRetry {
    completion: Option<RelationalMaterializationSuspensionCompletion>,
    branch: crate::basis::WorthQueryProductBranch,
    correspondence: Arc<WorthQueryApplicationOutputCorrespondence>,
    producer: ProducerQualification,
}

impl WorthQueryGeneratedOutputSuspensionRecovery {
    pub(in crate::domain_computation::primary_graph::product_operation::generated_materialization) fn new(
        product: crate::domain_computation::WorthQueryProductUnpublishedApplication,
        completion: Option<RelationalMaterializationSuspensionCompletion>,
        branch: crate::basis::WorthQueryProductBranch,
        correspondence: Arc<WorthQueryApplicationOutputCorrespondence>,
        producer: ProducerQualification,
    ) -> Self {
        Self {
            state: RecoveryState::Unpublished {
                product,
                retry: SuspensionRetry {
                    completion,
                    branch,
                    correspondence,
                    producer,
                },
            },
        }
    }

    pub fn product_branch(&self) -> crate::basis::WorthQueryProductBranch {
        match &self.state {
            RecoveryState::Unpublished { retry, .. }
            | RecoveryState::World { retry, .. }
            | RecoveryState::HandoffWorld { retry, .. }
            | RecoveryState::HandoffCleanup { retry, .. } => retry.branch,
            RecoveryState::PublishedWorld { settlement, .. }
            | RecoveryState::PublishedCleanup { settlement, .. } => settlement.retry.branch,
        }
    }

    pub fn next_actions(
        &self,
    ) -> Result<
        Vec<worth_runtime_world::facade::ProductUnpublishedNextAction>,
        worth_runtime_world::facade::RuntimeWorldRecoveryDenial,
    > {
        match &self.state {
            RecoveryState::Unpublished { product, .. } => Ok(product.next_actions().to_vec()),
            RecoveryState::World { recovery, .. }
            | RecoveryState::HandoffWorld { next: recovery, .. }
            | RecoveryState::HandoffCleanup { next: recovery, .. }
            | RecoveryState::PublishedWorld { recovery, .. } => {
                Ok(recovery.inspect()?.next_actions().to_vec())
            }
            RecoveryState::PublishedCleanup { .. } => Ok(Vec::new()),
        }
    }

    /// Hand back World's unpublished recovery handle when this recovery holds a
    /// single unpublished World record (`Unpublished` or `World`). States with
    /// handoff or pending cleanup custody return `Err(self)` intact.
    pub fn into_world_recovery(self) -> Result<WorthQueryProductUnpublishedRecovery, Self> {
        match self.state {
            RecoveryState::Unpublished { product, .. } => Ok(product.into_recovery()),
            RecoveryState::World { recovery, .. } => Ok(recovery),
            state @ (RecoveryState::HandoffWorld { .. }
            | RecoveryState::HandoffCleanup { .. }
            | RecoveryState::PublishedWorld { .. }
            | RecoveryState::PublishedCleanup { .. }) => Err(Self { state }),
        }
    }
}

/// A recovery step that did not finish: the stage it stopped at, and the
/// recovery handed back to continue.
pub struct WorthQueryGeneratedOutputSuspensionRecoveryFailure {
    stage: WorthQueryGeneratedOutputSuspensionRecoveryStage,
    recovery: WorthQueryGeneratedOutputSuspensionRecovery,
}

impl WorthQueryGeneratedOutputSuspensionRecoveryFailure {
    pub fn stage(&self) -> WorthQueryGeneratedOutputSuspensionRecoveryStage {
        self.stage.clone()
    }

    pub fn into_recovery(self) -> WorthQueryGeneratedOutputSuspensionRecovery {
        self.recovery
    }
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    fn continue_world(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        recovery: WorthQueryProductUnpublishedRecovery,
        retry: SuspensionRetry,
        needs_settlement: bool,
        request: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
        retirements: &mut OwnerCleanupRetirements,
    ) -> Result<
        WorthQuerySuspendedGeneratedOutput,
        WorthQueryGeneratedOutputSuspensionRecoveryFailure,
    > {
        if needs_settlement && recovery.continue_owner_settlement().is_err() {
            return Err(failure(
                WorthQueryGeneratedOutputSuspensionRecoveryStage::OwnerSettlement,
                RecoveryState::World { recovery, retry },
            ));
        }
        self.adopt_settled(execution, recovery, retry, request, retirements)
    }

    fn adopt_settled(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        recovery: WorthQueryProductUnpublishedRecovery,
        retry: SuspensionRetry,
        request: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
        retirements: &mut OwnerCleanupRetirements,
    ) -> Result<
        WorthQuerySuspendedGeneratedOutput,
        WorthQueryGeneratedOutputSuspensionRecoveryFailure,
    > {
        let source_read = {
            let _read = self.inner.runtime.product_runtime_ref().enter_named_read(crate::domain_computation::execution_runtime::product_world::read_consult::NamedRead::GeneratedRecoverySourceSelection);
            execution
                .consult()
                .map_err(|cause| {
                    Admission::Stopped(advancement_denial(cause).provider_denial_cause())
                })
                .and_then(|()| self.on_branch(retry.branch).select_with_request(execution))
        };
        let selected = match source_read {
            Ok(selected) => selected,
            Err(cause) => {
                return Err(failure(
                    match cause {
                        cause @ Admission::Stopped(_) => {
                            WorthQueryGeneratedOutputSuspensionRecoveryStage::SourceSelection(cause)
                        }
                        Admission::Refused(_)
                        | Admission::BridgeBasis(_)
                        | Admission::Activation(_) => {
                            WorthQueryGeneratedOutputSuspensionRecoveryStage::StaleOccurrence
                        }
                    },
                    RecoveryState::World { recovery, retry },
                ));
            }
        };
        let observation = selected.product().observation();
        if observation.lifecycle_incarnation() != retry.producer.output_occurrence
            || observation.reference_generation().get() != retry.producer.output_generation
        {
            return Err(failure(
                WorthQueryGeneratedOutputSuspensionRecoveryStage::StaleOccurrence,
                RecoveryState::World { recovery, retry },
            ));
        }
        let unpublished = match recovery.inspect() {
            Ok(unpublished) => unpublished,
            Err(_) => {
                return Err(failure(
                    WorthQueryGeneratedOutputSuspensionRecoveryStage::Inspection,
                    RecoveryState::World { recovery, retry },
                ));
            }
        };
        if unpublished
            .next_actions()
            .contains(&worth_runtime_world::facade::ProductUnpublishedNextAction::ReopenRequired)
        {
            return Err(failure(
                WorthQueryGeneratedOutputSuspensionRecoveryStage::ReopenRequired,
                RecoveryState::World { recovery, retry },
            ));
        }
        if retry.completion.is_none() {
            let stage = early_recovery_stage(&unpublished);
            return Err(failure(stage, RecoveryState::World { recovery, retry }));
        }
        let binding = selected.product().publication_binding();
        let prepared = match binding.prepare_settled_relational_adoption(&unpublished, request) {
            Ok(prepared) => prepared,
            Err(PublicationDenial::ClockMismatch) => {
                return Err(failure(
                    WorthQueryGeneratedOutputSuspensionRecoveryStage::ExecutionDenied(
                        worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::Resource(crate::domain_computation::primary_graph::WorthQueryManagedComputationResourceDenial::ForeignAdmissionClock),
                    ),
                    RecoveryState::World { recovery, retry },
                ))
            },
Err(PublicationDenial::Stopped(stop)) => {
                return Err(failure(
                    WorthQueryGeneratedOutputSuspensionRecoveryStage::ExecutionDenied(
                        advancement_denial(stop),
                    ),
                    RecoveryState::World { recovery, retry },
                ))
            }
            Err(PublicationDenial::Refused(_)) => {
                return Err(failure(
                    WorthQueryGeneratedOutputSuspensionRecoveryStage::AdoptionPreparation,
                    RecoveryState::World { recovery, retry },
                ))
            }
        };
        drop(unpublished);
        match prepared.execute(*execution) {
            Ok(PublicationOutcome::Performed(performed)) => {
                let commit = performed
                    .component_results()
                    .relational_commit_result()
                    .cloned()
                    .expect("settled adoption carries the exact Relational result");
                let mut publication = performed.consume();
                let observation = publication
                    .take_successor_observation()
                    .expect("settled adoption reserves its successor observation");
                self.finish_published(
                    execution,
                    recovery,
                    PublishedSuspensionSettlement {
                        publication: self.materialization_publication_binding(observation),
                        commit,
                        retry,
                    },
                    retirements,
                )
            }
            Err(PublicationDenial::ClockMismatch) => Err(failure(
                WorthQueryGeneratedOutputSuspensionRecoveryStage::ExecutionDenied(
                    worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::Resource(crate::domain_computation::primary_graph::WorthQueryManagedComputationResourceDenial::ForeignAdmissionClock),
                ),
                RecoveryState::World { recovery, retry },
            )),
Err(PublicationDenial::Stopped(stop)) => Err(failure(
                WorthQueryGeneratedOutputSuspensionRecoveryStage::ExecutionDenied(
                    advancement_denial(stop),
                ),
                RecoveryState::World { recovery, retry },
            )),
            Err(PublicationDenial::Refused(_)) => Err(failure(
                WorthQueryGeneratedOutputSuspensionRecoveryStage::AdoptionPublication,
                RecoveryState::World { recovery, retry },
            )),
            Ok(PublicationOutcome::ProductUnpublished(effects)) => {
                let next = self
                    .unpublished_materialization_from_binding(effects, &binding)
                    .into_recovery();
                self.finish_handoff(execution, recovery, next, retry, retirements)
            }
        }
    }
}

fn early_recovery_stage(
    unpublished: &crate::domain_computation::WorthQueryProductUnpublishedApplication,
) -> WorthQueryGeneratedOutputSuspensionRecoveryStage {
    use worth_runtime_world::facade::ProductUnpublishedNextAction as Action;
    let actions = unpublished.next_actions();
    if actions.contains(&Action::ReopenRequired) {
        WorthQueryGeneratedOutputSuspensionRecoveryStage::ReopenRequired
    } else if actions.contains(&Action::ReleaseObligations) {
        WorthQueryGeneratedOutputSuspensionRecoveryStage::ReleaseRequired
    } else {
        WorthQueryGeneratedOutputSuspensionRecoveryStage::AdoptionPreparation
    }
}

fn failure(
    stage: WorthQueryGeneratedOutputSuspensionRecoveryStage,
    state: RecoveryState,
) -> WorthQueryGeneratedOutputSuspensionRecoveryFailure {
    WorthQueryGeneratedOutputSuspensionRecoveryFailure {
        stage,
        recovery: WorthQueryGeneratedOutputSuspensionRecovery { state },
    }
}

mod retry_identity;
use retry_identity::retry_matches;
#[cfg(test)]
#[path = "recovery_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
