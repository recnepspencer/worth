//! Exact per-writer lineage and receipt settlement after the one World movement.
use super::custody::PendingPublicationRoot;
use super::*;
use crate::domain_computation::primary_graph::{
    output_lineage::RecordedSettlementIdentity, WorthQueryCommittedProductPublication,
};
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
        required_prerequisites,
        prepared_lineage_slot,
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
    if let Some(slot) = prepared_lineage_slot {
        slot.settle_published_output(
            execution,
            &provider.graph.source_owner_ref().invalidation_owner,
            provider.graph.output_lineage_ref(),
            runtime,
            after,
            &mut completed,
            consumed_outputs,
            required_prerequisites,
        );
    } else {
        assert!(
            required_prerequisites.is_none(),
            "managed publication must carry a prepared output lineage slot"
        );
    }
    (completed, original_completion)
}

/// Complete a settlement-rooted pending publication once all coupled members
/// have settled. No application attempt, idempotency, or root receipt is
/// fabricated: the settlement publishes its real World movement, predicate
/// notices, member emissions, retained checkpoints, and durable queue entries.
pub(super) fn finish_settlement(
    provider: &WorthQueryPrimaryGraphProvider,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    pending: &mut WorthQueryPendingApplicationPublication,
    retired: &mut PredicatePreparationRetirement,
    member_settlements: &[Arc<RecordedSettlementIdentity>],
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
    let publication = WorthQueryCommittedProductPublication::from_receipt(product_publication);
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
    record_settled_outputs(provider, &publication, member_settlements);
    completion.complete(
        crate::domain_computation::primary_graph::provider::WorthQueryPublishedSettlement {
            publication,
            committed: Arc::clone(&pending.committed),
        },
    );
}

fn record_settled_outputs(
    provider: &WorthQueryPrimaryGraphProvider,
    publication: &WorthQueryCommittedProductPublication,
    member_settlements: &[Arc<RecordedSettlementIdentity>],
) {
    if member_settlements.is_empty() {
        return;
    }
    let mut lineage = provider
        .graph
        .output_lineage_ref()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Ok(checkpoints) =
        lineage.retain_owned_settlement_checkpoints(member_settlements.iter().map(Arc::as_ref))
    else {
        return;
    };
    let settled = publication.composite_commit();
    if let Some(owner) = settled.owner_identity().durable() {
        let commit = worth_foundational::facade::DurableCompositeCommitIdentity::from_recorded(
            owner,
            settled.ordinal(),
        );
        lineage.enqueue_coupled_checkpoints(
            commit,
            publication.product_branch().name().as_str(),
            checkpoints,
        );
    }
}
