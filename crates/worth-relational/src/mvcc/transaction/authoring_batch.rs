//! Incremental edits to one ordinary worker's exact retained authoring body.
use super::{restage::staging, BranchBoundRelationalTransaction, RelationalTransactionStagingDenial};
use crate::transactions::data::{
    CreateIntent, EntityMutationIntent, MutationIntent, TransactionCommitError, WorkerIntentBatch,
};
use worth_execution::{ExecutionAllocationPolicy, ExecutionRequest};
use worth_relational_contracts::internal_port::transactions::data::outcomes::transaction_commit_error::origin_denial;

impl BranchBoundRelationalTransaction {
    /// Revise existing authoring slots and append intents to the same worker.
    /// Revisions preserve record identity, so the Native footprint need only
    /// index the appended suffix. A change of locus requires full replacement.
    /// Refusal leaves the prior authoring body available to read or roll back.
    pub fn edit_ordinary_authoring_body(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        revisions: Vec<(usize, MutationIntent)>,
        suffix: WorkerIntentBatch,
        content: &crate::content::RelationalContentAttachments,
        policy: ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<bool, TransactionCommitError> {
        if !self.is_ordinary_authoring_body() {
            return Err(origin_denial(
                "editing requires one ordinary authoring body",
            ));
        }
        let [current] = self.batches() else {
            return Ok(false);
        };
        if current.name != suffix.name
            || current.partition_key != suffix.partition_key
            || current.worker_local_only != suffix.worker_local_only
        {
            return Ok(false);
        }
        for (slot, next) in &revisions {
            execution.consult()?;
            if !current
                .intents
                .get(*slot)
                .is_some_and(|prior| same_locus(prior, next))
            {
                return Ok(false);
            }
        }
        self.admit_materialization_batch(&suffix).map_err(staging)?;
        let prepared = if suffix.intents.is_empty() {
            None
        } else {
            Some(
                self.overlay
                    .prepare_authoring_suffix(&suffix, &self.footprint, policy)
                    .map_err(staging)?,
            )
        };
        self.reserve_authoring_undo(revisions.len())?;
        self.overlay.batches[0]
            .intents
            .try_reserve(suffix.intents.len())
            .map_err(|_| origin_denial("ordinary authoring intent storage exhausted"))?;
        policy
            .check_live()
            .map_err(RelationalTransactionStagingDenial::from)
            .map_err(staging)?;
        self.replace_ordinary_authoring_content(execution, content)?;
        for (slot, next) in revisions {
            let prior = std::mem::replace(&mut self.overlay.batches[0].intents[slot], next);
            self.record_authoring_undo(slot, prior);
        }
        self.overlay.batches[0].intents.extend(suffix.intents);
        if let Some((index, footprint)) = prepared {
            self.overlay.index = index;
            self.footprint = footprint;
        }
        self.overlay.effective_records = Default::default();
        self.last_merged_plan = None;
        Ok(true)
    }
}

fn same_locus(old: &MutationIntent, new: &MutationIntent) -> bool {
    match (old, new) {
        (
            MutationIntent::Entity(EntityMutationIntent::UpdateFields(old)),
            MutationIntent::Entity(EntityMutationIntent::UpdateFields(new)),
        ) => old.entity_id == new.entity_id,
        (
            MutationIntent::Create(CreateIntent::Entity(old)),
            MutationIntent::Create(CreateIntent::Entity(new)),
        ) => {
            (old.partition_id, old.kind_id, &old.client_key)
                == (new.partition_id, new.kind_id, &new.client_key)
        }
        (
            MutationIntent::Create(CreateIntent::Relation(old)),
            MutationIntent::Create(CreateIntent::Relation(new)),
        ) => {
            (
                old.partition_id,
                old.kind_id,
                &old.client_key,
                &old.source,
                &old.target,
            ) == (
                new.partition_id,
                new.kind_id,
                &new.client_key,
                &new.source,
                &new.target,
            )
        }
        _ => false,
    }
}

/// The undo owns the original editable fields. Retain the live slot's owner
/// coordinates because client keys may have normalized since the savepoint.
pub(super) fn restore_authored_fields(current: &mut MutationIntent, prior: &mut MutationIntent) {
    match (current, prior) {
        (
            MutationIntent::Entity(EntityMutationIntent::UpdateFields(current)),
            MutationIntent::Entity(EntityMutationIntent::UpdateFields(prior)),
        ) => std::mem::swap(&mut current.fields, &mut prior.fields),
        (
            MutationIntent::Create(CreateIntent::Entity(current)),
            MutationIntent::Create(CreateIntent::Entity(prior)),
        ) => std::mem::swap(&mut current.fields, &mut prior.fields),
        (
            MutationIntent::Create(CreateIntent::Relation(current)),
            MutationIntent::Create(CreateIntent::Relation(prior)),
        ) => std::mem::swap(&mut current.fields, &mut prior.fields),
        _ => unreachable!("revisions preserve the slot's editable intent form"),
    }
}
