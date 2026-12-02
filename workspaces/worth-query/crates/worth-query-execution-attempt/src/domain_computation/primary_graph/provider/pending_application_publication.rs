//! Move-only recovery state for Query publication after Relational movement.
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductPublicationReceiptInternalPort as _;
pub mod custody;
pub use custody::WorthQueryPendingApplicationPublication;

use std::sync::Arc;

use crate::domain_computation::primary_graph::application_query::derived_view::{
    PredicatePreparationOwner, PredicatePreparationRetirement,
};

pub mod aftermath;
pub mod registry;
pub mod settlement;
pub mod stops;
pub use registry::WorthQueryApplicationPublicationRecoveryReservation;
use registry::WorthQueryPendingApplicationIdempotency;
use stops::basis_retention_failure;
use stops::bridge_head_failure;
use stops::failure;
use stops::snapshot_capacity_failure;

use super::session_commit::snapshot_admission_failure;
use super::WorthQueryPrimaryGraphApplicationAttempt;
use super::WorthQueryPrimaryGraphCommittedApplication;
use super::WorthQueryPrimaryGraphProvider;
use crate::domain_computation::WorthQueryProviderSessionFailure;
use crate::domain_computation::WorthQueryProviderSessionProtocolStage;
use crate::domain_computation::WorthQueryProviderSessionRecoveryPosture;

impl WorthQueryPrimaryGraphProvider {
    pub fn inspect_pending_application_idempotency(
        &self,
        occurrence: worth_runtime_world::facade::ProductBranchIncarnation,
    ) -> Option<Option<crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationIdempotencyBinding>>{
        let pending = self
            .pending_application_publications
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .slot(occurrence)?
            .inspect_idempotency()?;
        Some(match pending {
            WorthQueryPendingApplicationIdempotency::Reserved => None,
            WorthQueryPendingApplicationIdempotency::Pending(binding) => Some(binding),
        })
    }

    pub fn has_pending_application_publication_for_test(&self) -> bool {
        self.pending_application_publication_count_for_test() != 0
    }

    pub fn pending_application_publication_count_for_test(&self) -> usize {
        self.pending_application_publications
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .active_slot_count()
    }

    pub fn reserve_application_publication_recovery(
        &self,
        observation: &worth_runtime_world::facade::ProductBranchObservation,
        binding: Option<
            crate::domain_computation::primary_graph::WorthQueryApplicationIdempotencyBinding,
        >,
    ) -> Result<WorthQueryApplicationPublicationRecoveryReservation, &'static str> {
        registry::WorthQueryPendingApplicationPublicationRegistry::reserve(
            &self.pending_application_publications,
            observation.lifecycle_incarnation(),
            binding,
        )
    }

    pub fn install_and_publish_application(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        reservation: WorthQueryApplicationPublicationRecoveryReservation,
        pending: WorthQueryPendingApplicationPublication,
        predicate: &mut Option<PredicatePreparationOwner>,
        retired: &mut PredicatePreparationRetirement,
    ) -> Result<(), WorthQueryProviderSessionFailure> {
        let occurrence = pending.product_incarnation();
        reservation.install(pending, predicate);
        self.resume_pending_application_publication(execution, runtime, occurrence, retired)
    }

    /// Resume under the caller's branch coordination and defer subscriber callbacks to its release.
    pub fn resume_pending_on_branch(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        observation: &worth_runtime_world::facade::ProductBranchObservation,
        coordination: &super::WorthQueryApplicationBranchCommitCoordination<'_>,
    ) -> Result<(), WorthQueryProviderSessionFailure> {
        if !coordination.admits(observation) {
            return Err(failure(
                "pending publication requires its own branch coordination",
            ));
        }
        PredicatePreparationRetirement::in_branch(coordination, |retired| {
            self.graph.with_runtime(execution, |runtime| {
                self.resume_pending_application_publication(
                    execution,
                    runtime,
                    observation.lifecycle_incarnation(),
                    retired,
                )
            })
        })
    }

    pub fn resume_pending_application_publication(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        occurrence: worth_runtime_world::facade::ProductBranchIncarnation,
        retired: &mut PredicatePreparationRetirement,
    ) -> Result<(), WorthQueryProviderSessionFailure> {
        let Some(slot) = self
            .pending_application_publications
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .slot(occurrence)
        else {
            return Ok(());
        };
        let result = slot
            .with_pending(|pending| {
                let result = resume(execution, self, runtime, pending, retired);
                if result.is_err() {
                    pending.release_before(runtime);
                }
                if pending.is_settled() {
                    retired.retire(&mut pending.predicate);
                }
                result.map(|()| Arc::clone(&pending.committed))
            })
            .map_err(failure)?;
        let committed = result?;
        slot.complete();
        self.pending_application_publications
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove_exact(occurrence, &slot);
        self.retire_changed_history(execution, runtime, &committed);
        Ok(())
    }
}

fn resume(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    provider: &WorthQueryPrimaryGraphProvider,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    pending: &mut WorthQueryPendingApplicationPublication,
    retired: &mut PredicatePreparationRetirement,
) -> Result<(), WorthQueryProviderSessionFailure> {
    let commit_id = pending.committed.envelope().commit.commit_id;
    if provider.take_failed_post_commit_snapshot() {
        return Err(snapshot_capacity_failure(
            "injected post-commit snapshot admission failure",
        ));
    }
    let after = runtime
        .snapshots()
        .snapshot_for_observation(&pending.next_basis.observation())
        .map_err(|denial| {
            snapshot_admission_failure(
                WorthQueryProviderSessionProtocolStage::Commit,
                denial.into(),
                "application commit basis could not open its post-commit snapshot",
            )
            .with_recovery_posture(WorthQueryProviderSessionRecoveryPosture::RecoveryRequired)
        })?;
    let result = publish_with_snapshot(
        execution, provider, runtime, pending, &after, commit_id, retired,
    );
    crate::relational_snapshot_release::release_query_snapshot(runtime, &after);
    result
}

fn publish_with_snapshot(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    provider: &WorthQueryPrimaryGraphProvider,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    pending: &mut WorthQueryPendingApplicationPublication,
    after: &worth_relational::facade::snapshots::SnapshotHandle,
    commit_id: worth_relational::facade::history::CommitId,
    retired: &mut PredicatePreparationRetirement,
) -> Result<(), WorthQueryProviderSessionFailure> {
    if pending.next_basis.observation().commit_id() != Some(commit_id) {
        return Err(failure(
            "application commit basis does not select the published commit",
        ));
    }
    let is_settlement = matches!(pending.root, custody::PendingPublicationRoot::Settlement(_));
    if !is_settlement {
        prepare_writer(execution, provider, runtime, pending, after)?;
    }
    if pending.receipt_basis_lease.is_none() {
        pending.receipt_basis_lease = Some(
            runtime
                .retain_component_basis(&pending.next_basis)
                .map_err(basis_retention_failure)?,
        );
    }
    provider
        .graph
        .bind_truth_head_basis_in_runtime(runtime, &pending.next_basis)
        .map_err(bridge_head_failure)?;
    let dispatch_claims = usize::from(pending.has_dispatch_outbox())
        + pending
            .members
            .iter()
            .filter(|member| {
                member
                    .pending
                    .as_ref()
                    .expect("member pending custody")
                    .has_dispatch_outbox()
            })
            .count();
    for member in &mut pending.members {
        prepare_writer(
            execution,
            provider,
            runtime,
            member.pending.as_mut().expect("performed writer"),
            after,
        )?;
    }
    if provider.take_panicked_pending_application_publication() {
        panic!("injected unwind after performed World publication reached terminal cutover");
    }
    provider
        .receipt_basis_retention
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .retain_group(
            commit_id,
            pending
                .receipt_basis_lease
                .take()
                .expect("one group receipt basis"),
            dispatch_claims,
        );
    // Final support ranked the group in consumption order before the World
    // commit, refusing a cycle: each member finishes after every member its
    // consumptions settle against.
    let mut order = (0..pending.members.len()).collect::<Vec<_>>();
    order.sort_by_key(|&ordinal| pending.members[ordinal].consumption_rank);
    let mut member_settlements = Vec::new();
    for ordinal in order {
        let member = &mut pending.members[ordinal];
        let leaf = member
            .pending
            .as_mut()
            .expect("group keeps member until shared cutover");
        let (mut completed, original_completion) =
            settlement::finish_writer(execution, provider, runtime, leaf, after, commit_id, None);
        // A member has a real receipt, but the root owns the one product delivery
        // and history lifecycle. Native publication custody remains on its slot.
        completed.detach_coupled_delivery();
        if let Some(root) = pending.application_root() {
            root.application
                .complete_coupled_member(ordinal, completed.clone());
        } else if let Some(identity) = completed.exact_output_settlement() {
            member_settlements.push(Arc::clone(identity));
        }
        original_completion.complete(completed);
    }
    if is_settlement {
        settlement::finish_settlement(provider, runtime, pending, retired, &member_settlements);
        return Ok(());
    }
    let (completed, original_completion) = settlement::finish_writer(
        execution,
        provider,
        runtime,
        pending,
        after,
        commit_id,
        Some(retired),
    );
    let settled = completed
        .committed_product_publication()
        .composite_commit()
        .clone();
    if let Some(owner) = settled.owner_identity().durable() {
        let commit = worth_foundational::facade::DurableCompositeCommitIdentity::from_recorded(
            owner,
            settled.ordinal(),
        );
        let branch = completed
            .committed_product_publication()
            .product_branch()
            .name()
            .as_str();
        let mut lineage = provider
            .graph
            .output_lineage_ref()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = lineage.enqueue_coupled_outputs_from_committed(commit, branch, &completed);
    }
    let mut indexed = completed.clone();
    drop(indexed.take_history());
    original_completion.complete(completed);
    provider
        .completed_commit_evidence
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .record(indexed);
    Ok(())
}

fn prepare_writer(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    provider: &WorthQueryPrimaryGraphProvider,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    pending: &mut WorthQueryPendingApplicationPublication,
    after: &worth_relational::facade::snapshots::SnapshotHandle,
) -> Result<(), WorthQueryProviderSessionFailure> {
    let Some(root) = pending.application_root_mut() else {
        return Ok(());
    };
    // Custody is already registered in pending publication. Report the exact
    // read stop once; recovery keeps the evidence and can verify its source.
    if let Some(cause) = root.source_read_stop.take() {
        return Err(WorthQueryProviderSessionFailure::checked_read_stopped(
            super::relational_execution_denial::relational_execution_kind(cause, None),
            WorthQueryProviderSessionProtocolStage::Commit,
            "postcommit source read stopped",
        )
        .with_recovery_posture(WorthQueryProviderSessionRecoveryPosture::RecoveryRequired));
    }
    if let Some(slot) = &root.prepared_lineage_slot {
        slot.seal_published_source(execution, runtime, after)
            .map_err(WorthQueryProviderSessionFailure::managed_source_publication)?;
    }
    aftermath::seal(execution, provider, runtime, pending, after)?;
    let root = pending
        .application_root()
        .expect("performed original remains in pending custody");
    provider
        .seal_correction_material(&root.application, execution)
        .map_err(|cause| {
            failure("original correction material publication remains in custody")
                .with_correction_material_denial(cause)
        })?;
    if let Some(causality) = root.attempt.aftermath_causality() {
        provider
            .release_correction_preparation(
                causality.prepared_correction(),
                &root.application,
                execution,
            )
            .map_err(|cause| {
                failure("correction material pin release remains in custody")
                    .with_correction_material_denial(cause)
            })?;
    }
    Ok(())
}

pub mod court_doors_for_test;
