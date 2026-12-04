//! Exact per-writer lineage and receipt settlement after the one World movement.
use super::custody::PendingPublicationRoot;
use super::*;
use worth_query_execution_lineage::facade::ports::CommittedProductPublicationInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;

pub(super) fn finish_writer(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    provider: &WorthQueryPrimaryGraphProvider,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    pending: &mut WorthQueryPendingApplicationPublication,
    after: &worth_relational::facade::snapshots::SnapshotHandle,
    commit_id: worth_relational::facade::history::CommitId,
    retired: Option<&mut PredicatePreparationRetirement>,
) -> (
    WorthQueryPrimaryGraphCommittedApplication,
    super::super::original_attempt_completion::OriginalCompletionPublisher,
) {
    let PendingPublicationRoot::Application(root) =
        std::mem::replace(&mut pending.root, PendingPublicationRoot::Settled)
    else {
        unreachable!("application writer finish requires an unsettled application root")
    };
    let custody::PendingApplicationRoot {
        mut attempt,
        application: mut completed,
        emitted_effect_count,
        outcome_identity,
        mut required_prerequisites,
        mut prepared_lineage_slot,
        ..
    } = *root;
    let committed_product_publication = completed.committed_product_publication().clone();
    // The output's lineage record and its settlement row hold the consumed
    // outputs; the completed receipt evidence never does.
    let original_completion = attempt.affinity().take_original_completion_publisher();
    for consumed in attempt.consumed_outputs() {
        if let Some(link) = consumed.applied() {
            let selected = runtime
                .read_truth()
                .positioned_snapshot(after)
                .expect("final publication retains its actual committed snapshot");
            link.settle(&selected);
        }
    }
    let consumed_outputs = attempt.retain_consumed_outputs();
    let outstanding = attempt.take_outstanding_dispatch_reservation();
    if let Some(retired) = retired {
        let predicate = pending.predicate.as_ref().map(|owner| {
            owner.publication_for(
                attempt.affinity().product_publication().observation(),
                &committed_product_publication,
            )
        });
        let causality = attempt.publish_group_causality(
            provider,
            committed_product_publication,
            predicate,
            pending.group_emissions.take(),
            retired,
        );
        assert_eq!(causality.emitted_effect_count(), emitted_effect_count);
        assert_eq!(causality.outcome_identity(), outcome_identity);
    }
    if let Some(outstanding) = outstanding {
        outstanding.commit(commit_id, completed.committed_product_publication());
    }
    pending.release_before(runtime);
    assert!(
        required_prerequisites.is_none() || prepared_lineage_slot.is_some(),
        "managed publication must carry a prepared output lineage slot"
    );
    let recorded = prepared_lineage_slot
        .take()
        .map(|slot| slot.record(&completed, Arc::clone(&consumed_outputs)));
    let settlement_identity = recorded
        .as_ref()
        .map(|recorded| Arc::clone(&recorded.identity));
    if let Some(identity) = settlement_identity.as_ref() {
        completed.retain_exact_output_settlement(Arc::clone(identity));
    }
    let work_membership = required_prerequisites
        .as_ref()
        .and_then(|prerequisites| prerequisites.work_membership());
    let superseded = required_prerequisites.take().map(|prerequisites| {
        prerequisites.publish(Arc::clone(
            settlement_identity
                .as_ref()
                .expect("managed producer publication records its exact output settlement"),
        ))
    });
    if let Some(identity) = settlement_identity {
        let failure_membership = work_membership.clone();
        let owner = &provider.graph.source_owner_ref().invalidation_owner;

        let registration_result = crate::domain_computation::primary_graph::output_lineage::invalidation::register_completed(execution, owner, &completed, recorded.as_ref().expect("performed lineage was recorded").computation_source, recorded.as_ref().expect("performed lineage was recorded").computation_registration, &consumed_outputs, runtime, after, Arc::clone(&identity), work_membership, recorded
                .as_ref()
                .and_then(|recorded| recorded.output_witness.as_ref())
                .and_then(|witness| witness.get()));
        if let Err(reason) = registration_result {
            owner.retain_output_selection_visibility(after.branch_id(), &identity);
            provider
                .graph
                .output_lineage_ref()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .require_settlement_verification(&identity, reason);
            if let Some(membership) = failure_membership {
                let prior = membership.mark_local_required(Arc::clone(&identity));
                drop(prior);
            }
        }
    }
    // The newest row is registered: the generation it displaced retires,
    // with whatever its demand supersedes when a demand manages it.
    let owner = &provider.graph.source_owner_ref().invalidation_owner;
    let displaced = recorded.and_then(|recorded| recorded.displaced);
    match (superseded, displaced) {
        (Some(superseded), displaced) => {
            // Committed discovery cannot refuse and orphan the displaced settlement.
            superseded.retire(displaced, owner);
        }
        (None, Some(displaced)) => {
            drop(owner.retire_released([displaced]));
        }
        (None, None) => {}
    }
    (completed, original_completion)
}

/// Complete a settlement-rooted pending publication once all coupled members
/// have settled. No application attempt, idempotency, or root receipt is
/// fabricated: the settlement publishes its real World movement, predicate
/// notices, member emissions, and durable coupled-output queue entries.
pub(super) fn finish_settlement(
    provider: &WorthQueryPrimaryGraphProvider,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    pending: &mut WorthQueryPendingApplicationPublication,
    retired: &mut PredicatePreparationRetirement,
    member_settlements: &[Arc<
        crate::domain_computation::primary_graph::output_lineage::RecordedSettlementIdentity,
    >],
) {
    let PendingPublicationRoot::Settlement(root) =
        std::mem::replace(&mut pending.root, PendingPublicationRoot::Settled)
    else {
        unreachable!("settlement finish requires an unsettled settlement root")
    };
    let custody::PendingSettlementRoot {
        product_publication,
        before_observation,
        causality_delivery,
        completion,
    } = *root;
    pending.release_before(runtime);
    let publication =
        crate::domain_computation::primary_graph::WorthQueryCommittedProductPublication::from_receipt(
            product_publication,
        );
    let settled = publication.composite_commit().clone();
    let notices = pending
        .predicate
        .as_ref()
        .map(|owner| owner.publication_for(&before_observation, &publication));
    let emissions = pending.group_emissions.take().unwrap_or_else(|| {
        crate::domain_computation::primary_graph::application_attempt::WorthQueryAdmittedApplicationEmissionBatch::admit(Vec::new())
            .expect("empty settlement emission batch")
    });
    let (_, live_wakes) = provider.enqueue_application_commit_causality(
        causality_delivery,
        publication.clone(),
        emissions,
        notices,
    );
    retired.retain_wakes(live_wakes);
    if let Some(owner) = settled.owner_identity().durable() {
        let commit = worth_foundational::facade::DurableCompositeCommitIdentity::from_recorded(
            owner,
            settled.ordinal(),
        );
        let branch = publication.product_branch().name().as_str();
        let mut lineage = provider
            .graph
            .output_lineage_ref()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = lineage.enqueue_coupled_outputs_from_settlements(
            commit,
            branch,
            member_settlements.iter().map(Arc::as_ref),
        );
    }
    completion.complete(
        crate::domain_computation::primary_graph::provider::WorthQueryPublishedSettlement {
            publication,
            committed: Arc::clone(&pending.committed),
        },
    );
}
