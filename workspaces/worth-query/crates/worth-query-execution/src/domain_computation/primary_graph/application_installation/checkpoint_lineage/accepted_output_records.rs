//! Read accepted output records from both the durable obligation fold and
//! checkpoint prerequisites still carried by original output demands.
use std::sync::Arc;

use worth_foundational::facade::DurableCompositeCommitIdentity;
use worth_query_execution_lineage::facade::ports::ApplicationOutputLineageInternalPort as _;
use worth_runtime_world::facade::ProductBranchObservation;

use crate::domain_computation::primary_graph::query_obligations::{
    history::QueryObligationHistory, QueryAcceptedOutputRecord, QueryObligationDenial as Denial,
};
use crate::domain_computation::primary_graph::{
    application_output_demand::{
        WorthQueryAcceptedOutputCheckpointIdentity, WorthQueryReadmittedAcceptedOutput,
    },
    output_lineage::WorthQueryApplicationOutputLineage,
    WorthQueryApplicationOutputCorrespondence,
};

pub(super) fn read(
    history: &QueryObligationHistory,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<Vec<QueryAcceptedOutputRecord>, Denial> {
    let mut records = history
        .accepted_outputs()
        .into_iter()
        .map(|row| history.open_accepted_output(execution, row))
        .collect::<Result<Vec<_>, _>>()?;
    for (commit, branch, payload) in history.output_checkpoint_prerequisites() {
        let checkpoint =
            crate::domain_computation::primary_graph::application_checkpoint::accepted_output::decode(&payload, execution)
                .map_err(|_| Denial::MalformedFrame)?;
        records.push(QueryAcceptedOutputRecord {
            commit,
            branch,
            producer: checkpoint.producer.as_ref().clone(),
            scope: (
                checkpoint.scope.partition_id(),
                checkpoint.scope.local_slot(),
                checkpoint.scope.generation(),
            ),
            partition: checkpoint.source_partition,
            payload,
        });
    }
    Ok(records)
}

pub(super) struct Decoded {
    pub(super) commit: DurableCompositeCommitIdentity,
    pub(super) branch: String,
    pub(super) producer: String,
    pub(super) observation: ProductBranchObservation,
    pub(super) checkpoint: WorthQueryAcceptedOutputCheckpointIdentity,
    pub(super) correspondence: Arc<WorthQueryApplicationOutputCorrespondence>,
    pub(super) keep_other_bindings: bool,
}

pub(super) fn latest(
    decoded: Vec<Decoded>,
    lineage: &WorthQueryApplicationOutputLineage,
) -> Result<Vec<WorthQueryReadmittedAcceptedOutput>, Denial> {
    let mut accepted = Vec::new();
    let mut latest_slot = std::collections::BTreeMap::new();
    let mut latest_family = std::collections::BTreeMap::new();
    for Decoded {
        commit,
        branch,
        producer,
        checkpoint,
        correspondence,
        ..
    } in &decoded
    {
        let slot_key = (
            branch.clone(),
            commit.owner(),
            producer.clone(),
            checkpoint.scope,
            checkpoint.source_partition,
        );
        latest_slot
            .entry(slot_key)
            .and_modify(|max: &mut u64| *max = (*max).max(commit.ordinal()))
            .or_insert(commit.ordinal());
        if let Some((family, role)) = lineage
            .checkpoint_family_role(correspondence.binding_type())
            .map_err(|_| Denial::ObligationSubjectMismatch)?
            && let Some(entity) = correspondence.publication_entity_for_role(role)
        {
            let family_key = (
                branch.clone(),
                commit.owner(),
                family.to_owned(),
                role.to_owned(),
                checkpoint.scope,
                checkpoint.source_partition,
                entity,
            );
            latest_family
                .entry(family_key)
                .and_modify(|max: &mut u64| *max = (*max).max(commit.ordinal()))
                .or_insert(commit.ordinal());
        }
    }
    let mut seen_slots = std::collections::BTreeSet::new();
    for Decoded {
        commit,
        branch,
        producer,
        observation,
        checkpoint,
        correspondence,
        keep_other_bindings,
    } in decoded.into_iter().rev()
    {
        let slot_key = (
            branch.clone(),
            commit.owner(),
            producer,
            checkpoint.scope,
            checkpoint.source_partition,
        );
        if latest_slot.get(&slot_key).copied() != Some(commit.ordinal()) {
            continue;
        }
        if let Some((family, role)) = lineage
            .checkpoint_family_role(correspondence.binding_type())
            .map_err(|_| Denial::ObligationSubjectMismatch)?
            && let Some(entity) = correspondence.publication_entity_for_role(role)
        {
            let family_key = (
                branch,
                commit.owner(),
                family.to_owned(),
                role.to_owned(),
                checkpoint.scope,
                checkpoint.source_partition,
                entity,
            );
            if !keep_other_bindings
                && latest_family.get(&family_key).copied() != Some(commit.ordinal())
            {
                continue;
            }
        }
        if !seen_slots.insert(slot_key) {
            continue;
        }
        accepted.push(WorthQueryReadmittedAcceptedOutput {
            observation: Some(observation),
            checkpoint,
            correspondence,
        });
    }
    Ok(accepted)
}
