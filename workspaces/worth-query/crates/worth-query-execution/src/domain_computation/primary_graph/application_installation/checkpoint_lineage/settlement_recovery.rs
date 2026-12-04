//! Prepared groups become accepted only through their exact durable World occurrence.
use super::*;
use crate::domain_computation::primary_graph::query_obligations::{
    QueryAcceptedOutputRecord, QueryObligationDenial as Denial,
};
use std::num::NonZeroUsize;
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::DurableCompositeCommitIdentity;
use worth_query_execution_lineage::facade::primary_graph::application_checkpoint::{
    self as checkpoint, CheckpointCursor,
};
use worth_relational::facade::{
    history::CommitId, publication::RecordStructuralChange, transactions::RecordRef,
};
use worth_runtime_world::facade::{
    ProductBranchIncarnation, ProductBranchObservation, RuntimeWorldObservationPort,
    WorldProgramActivationHistory,
};

pub(super) fn readmit<Schema: ApplicationSchema + 'static>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    originals: &WorldProgramActivationHistory,
    execution: &ExecutionRequest<'_, '_>,
    observe_head: &mut impl FnMut(ProductBranchIncarnation) -> Result<ProductBranchObservation, Denial>,
) -> Result<(), Denial> {
    let Some(support) = application.installed_program_support() else {
        return Ok(());
    };
    let groups = support.lifecycle().prepared_settlement_outputs();

    if groups.is_empty() {
        return Ok(());
    }
    let world = application
        .inner
        .runtime
        .product_runtime_ref()
        .owner_ref()
        .observation_port();
    let branches = world
        .installed_product_branches(execution)
        .map_err(|_| Denial::ObligationSubjectMismatch)?;
    for group in groups {
        let first = group.first().ok_or(Denial::MalformedFrame)?;
        let Some(original) = originals.recorded_entry(first.commit) else {
            // The released-original pass discharges this group only when World proves release.
            continue;
        };
        let historical = original.incarnation();
        if original.branch().name() != first.branch
            || originals.branch_status(historical) != Some(WorldCheckpointBranchStatus::Live)
        {
            continue;
        }
        let occurrence = branches
            .branches()
            .iter()
            .find(|branch| {
                branch.owner_identity().durable() == Some(first.commit.owner())
                    && branch.lifecycle_incarnation().ordinal() == historical.ordinal()
            })
            .ok_or(Denial::ObligationSubjectMismatch)?
            .lifecycle_incarnation();
        let selected =
            exact_observation(&world, observe_head(occurrence)?, first.commit, execution)?;
        let mut group = group
            .into_iter()
            .map(|row| support.lifecycle().open_accepted_output(execution, row))
            .collect::<Result<Vec<_>, _>>()?;
        readmit_group(application, execution, &selected, &mut group)?;
        support
            .lifecycle()
            .record_accepted_output_group(execution, group)?;
    }
    Ok(())
}

fn exact_observation(
    world: &RuntimeWorldObservationPort,
    head: ProductBranchObservation,
    commit: DurableCompositeCommitIdentity,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<ProductBranchObservation, Denial> {
    let selects = |identity: &worth_runtime_world::facade::CompositeCommitIdentity| {
        identity.owner_identity().durable() == Some(commit.owner())
            && identity.ordinal() == commit.ordinal()
    };
    if selects(head.selected_commit()) {
        return Ok(head);
    }
    let mut history = world
        .trace_product_branch_ancestry(execution, head.lifecycle_incarnation(), None)
        .map_err(|_| Denial::ObligationSubjectMismatch)?;
    loop {
        if let Some(index) = history
            .commits()
            .position(|entry| selects(entry.identity()))
        {
            return world
                .observe_product_branch_history_entry(&history, index)
                .map_err(|_| Denial::ObligationSubjectMismatch);
        }
        if history.is_complete() {
            return Err(Denial::ObligationSubjectMismatch);
        }
        history = world
            .continue_product_branch_ancestry(execution, &history, None)
            .map_err(|_| Denial::ObligationSubjectMismatch)?;
    }
}

fn readmit_group<Schema: ApplicationSchema + 'static>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    selected: &ProductBranchObservation,
    rows: &mut [QueryAcceptedOutputRecord],
) -> Result<(), Denial> {
    let graph = application.inner.runtime.primary_provider_ref().graph_ref();
    let basis = selected.basis().relational_basis().observation();
    let commit = basis.commit_id().ok_or(Denial::ObligationSubjectMismatch)?;
    graph.with_runtime(execution, |runtime| {
        let retired = retired_entities(runtime, execution, commit)?;
        let snapshot = runtime
            .snapshots()
            .snapshot_for_observation(&basis)
            .map_err(|_| Denial::ObligationSubjectMismatch)?;
        let result = rows.iter_mut().try_for_each(|row| {
            readmit_member(application, execution, runtime, &snapshot, &retired, row)
        });
        runtime
            .snapshots()
            .release_snapshot(&snapshot)
            .map_err(|_| Denial::ObligationSubjectMismatch)?;
        result
    })
}

fn retired_entities(
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    commit: CommitId,
) -> Result<std::collections::BTreeSet<worth_relational::facade::identity::EntityId>, Denial> {
    let patches = runtime
        .history()
        .bounded_canonical_commit_patches(execution, commit, NonZeroUsize::MAX)
        .map_err(|_| Denial::ObligationSubjectMismatch)?;
    Ok(patches
        .into_iter()
        .filter_map(|patch| match (patch.structural_change, patch.target) {
            (RecordStructuralChange::Deleted, RecordRef::Entity(entity)) => Some(entity),
            _ => None,
        })
        .collect())
}

fn readmit_member<Schema: ApplicationSchema + 'static>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    retired: &std::collections::BTreeSet<worth_relational::facade::identity::EntityId>,
    row: &mut QueryAcceptedOutputRecord,
) -> Result<(), Denial> {
    use worth_query_execution_attempt::facade::primary_graph::provider::application_attempt_state::commit_preparation::relational_commit::evidence_seal::postcommit_currentness::{
        PreparedSourceFactRebase, rebase,
    };
    use worth_query_execution_lineage::facade::primary_graph::output_lineage::PreparedNativeOutputWitness;
    let malformed = |_| Denial::MalformedFrame;
    let mut cursor = CheckpointCursor::new(&row.payload);
    let count = cursor.next_u32().map_err(malformed)? as usize;
    let bytes = cursor
        .next_bytes(count.checked_mul(4).ok_or(Denial::MalformedFrame)?)
        .map_err(malformed)?;
    let moved = bytes
        .chunks_exact(4)
        .map(|one| u32::from_be_bytes(one.try_into().expect("four-byte chunks")) as usize)
        .collect::<Vec<_>>();
    let mut identity = checkpoint::accepted_output::read(&mut cursor, execution)
        .map_err(|_| Denial::MalformedFrame)?;
    if !cursor.is_empty() || moved.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(Denial::MalformedFrame);
    }
    if identity.producer.as_str() != row.producer
        || identity.source_partition != row.partition
        || (
            identity.scope.partition_id(),
            identity.scope.local_slot(),
            identity.scope.generation(),
        ) != row.scope
    {
        return Err(Denial::ObligationSubjectMismatch);
    }
    let correspondence = application
        .inner
        .installed_producers
        .readmit_checkpoint_output(&application.inner.installed_schema, &identity, execution)
        .map_err(|_| Denial::ObligationSubjectMismatch)?;
    if let Some(raw) = identity.producer_facts.take() {
        let facts = checkpoint::facts::decode_for_wire_version(
            &raw,
            identity.producer_fact_wire_version,
            None,
            execution.allocation_policy(),
        )
        .map_err(|_| Denial::MalformedFrame)?;
        if moved.last().is_some_and(|ordinal| *ordinal >= facts.len()) {
            return Err(Denial::MalformedFrame);
        }
        let prepared = PreparedSourceFactRebase::prepare_settlement_recovery(
            facts, moved.into(),
            crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StorageControl::new(
                execution.allocation_policy(), None,
            ),
        ).map_err(|_| Denial::ObligationSubjectMismatch)?;
        let rebased = rebase(execution, runtime, snapshot, prepared, retired, true);
        if !rebased.superseded_by_own_effect().any(|_| true)
            && let Ok(facts) = rebased.retained()
        {
            let layout = application
                .inner
                .runtime
                .primary_provider_ref()
                .graph_ref()
                .layout_ref();
            let witness =
                PreparedNativeOutputWitness::prepare_republication(&correspondence, layout)
                    .map_err(|_| Denial::ObligationSubjectMismatch)?
                    .and_then(|witness| witness.finish(&correspondence, runtime, snapshot));
            identity.producer_facts = match witness.as_ref().and_then(|witness| witness.get()) {
                Some(witness) => checkpoint::capture::output_facts::encode(&facts, witness),
                None => checkpoint::facts::encode(&facts),
            }
            .map(Arc::new);
        }
    } else if !moved.is_empty() {
        return Err(Denial::MalformedFrame);
    }
    identity.producer_fact_wire_version = if identity.producer_facts.is_some() {
        checkpoint::facts::WIRE_VERSION
    } else {
        0
    };
    row.payload = checkpoint::accepted_output::encode(&identity, execution.allocation_policy())
        .map_err(|_| Denial::MalformedFrame)?;
    Ok(())
}
