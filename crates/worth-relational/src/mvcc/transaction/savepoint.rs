use crate::transactions::data::{
    CommitConflict, ConflictClass, MutationIntent, RollbackOutcome, RollbackSummary, SavepointId,
    TransactionCommitError,
};
use worth_relational_contracts::internal_port::mvcc::transaction::staging::RelationalTransactionStagingDenialOwnerPort as _;
use worth_relational_contracts::internal_port::transactions::data::outcomes::commit_conflict::CommitConflictOwnerPort as _;

#[derive(Debug)]
pub(crate) struct RelationalTransactionSavepoint {
    replaced_body: Option<Box<DisplacedBody>>,
    has_direct_reads: bool,
    content: crate::content::RelationalContentAttachments,
    id: SavepointId,
    retained_batch_count: usize,
    first_batch_len: usize,
    revisions: Vec<(usize, MutationIntent)>,
    footprint: super::RelationalTransactionFootprint,
    index: super::staging_storage::OrderedStore<super::index_row::IndexRow>,
    normalization_generation: u64,
    effective_records: super::effective_records::EffectiveRecords,
}

impl RelationalTransactionSavepoint {
    fn capture(transaction: &super::BranchBoundRelationalTransaction, id: SavepointId) -> Self {
        Self {
            replaced_body: None,
            has_direct_reads: transaction.has_direct_reads,
            content: transaction.content.clone(),
            id,
            retained_batch_count: transaction.batches().len(),
            first_batch_len: transaction
                .batches()
                .first()
                .map_or(0, |batch| batch.intents.len()),
            revisions: Vec::new(),
            footprint: transaction.footprint.clone(),
            index: transaction.overlay.index.clone(),
            normalization_generation: transaction.overlay.normalization_generation,
            effective_records: transaction.overlay.effective_records.clone(),
        }
    }

    pub(crate) const fn id(&self) -> SavepointId {
        self.id
    }

    pub(crate) const fn retained_batch_count(&self) -> usize {
        self.retained_batch_count
    }

    pub(crate) fn footprint(&self) -> &super::RelationalTransactionFootprint {
        &self.footprint
    }
    fn record_revision(&mut self, slot: usize, prior: MutationIntent) {
        if slot < self.first_batch_len
            && !self.revisions.iter().any(|(recorded, _)| *recorded == slot)
        {
            self.revisions.push((slot, prior));
        }
    }
}

impl super::BranchBoundRelationalTransaction {
    pub fn create_savepoint(
        &mut self,
    ) -> Result<SavepointId, super::RelationalTransactionStagingDenial> {
        if self.savepoints.len() >= self.maximum_savepoints {
            return Err(
                super::RelationalTransactionStagingDenial::SavepointCapacityExhausted {
                    maximum_savepoints: self.maximum_savepoints,
                },
            );
        }
        let savepoint_id = SavepointId(self.next_savepoint_ordinal);
        let next_savepoint_ordinal = self
            .next_savepoint_ordinal
            .checked_add(1)
            .ok_or(super::RelationalTransactionStagingDenial::SavepointIdentityExhausted)?;
        let savepoint = RelationalTransactionSavepoint::capture(self, savepoint_id);
        self.savepoints.push(savepoint);
        self.next_savepoint_ordinal = next_savepoint_ordinal;
        Ok(savepoint_id)
    }

    /// Keep the current transaction body and retire its most recent savepoint.
    /// The outer savepoint, if present, still owns everything it may roll back.
    pub fn release_savepoint(&mut self, savepoint_id: SavepointId) -> Result<(), CommitConflict> {
        if self
            .savepoints
            .last()
            .is_none_or(|point| point.id() != savepoint_id)
        {
            return Err(invalid_savepoint(savepoint_id));
        }
        self.reserve_parent_authoring_undo(savepoint_id)?;
        let released = self
            .savepoints
            .pop()
            .expect("most recent savepoint checked");
        if let Some(parent) = self.savepoints.last_mut()
            && parent.replaced_body.is_none()
        {
            parent.replaced_body = released.replaced_body;
            for (slot, prior) in released.revisions {
                parent.record_revision(slot, prior);
            }
        }
        Ok(())
    }

    pub(super) fn reserve_authoring_undo(
        &mut self,
        additional: usize,
    ) -> Result<(), TransactionCommitError> {
        if let Some(point) = self.savepoints.last_mut()
            && point.replaced_body.is_none()
        {
            point.revisions.try_reserve(additional).map_err(|_| {
                worth_relational_contracts::internal_port::transactions::data::outcomes::transaction_commit_error::origin_denial(
                    "ordinary authoring undo storage exhausted",
                )
            })?;
        }
        Ok(())
    }

    pub(super) fn record_authoring_undo(&mut self, slot: usize, prior: MutationIntent) {
        if let Some(point) = self.savepoints.last_mut()
            && point.replaced_body.is_none()
        {
            point.record_revision(slot, prior);
        }
    }

    fn reserve_parent_authoring_undo(&mut self, id: SavepointId) -> Result<(), CommitConflict> {
        let Some((released, ancestors)) = self.savepoints.split_last_mut() else {
            return Err(invalid_savepoint(id));
        };
        if let Some(parent) = ancestors.last_mut()
            && parent.replaced_body.is_none()
        {
            parent
                .revisions
                .try_reserve(released.revisions.len())
                .map_err(|_| {
                    super::RelationalTransactionStagingDenial::CardinalityOverflow.into_conflict()
                })?;
        }
        Ok(())
    }

    pub(super) fn replace_authoring_overlay(
        &mut self,
        overlay: super::DetachedRelationalTransactionOverlay,
        footprint: super::RelationalTransactionFootprint,
    ) {
        let old = DisplacedBody {
            overlay: std::mem::replace(&mut self.overlay, overlay),
            pending_symbols: self.pending_symbols.take(),
        };
        if let Some(savepoint) = self.savepoints.last_mut()
            && savepoint.replaced_body.is_none()
        {
            savepoint.replaced_body = Some(Box::new(old));
        }
        self.footprint = footprint;
        self.last_merged_plan = None;
    }

    pub fn rollback_to_savepoint(
        &mut self,
        savepoint_id: SavepointId,
    ) -> Result<RollbackOutcome, CommitConflict> {
        let Some(index) = self
            .savepoints
            .iter()
            .position(|candidate| candidate.id() == savepoint_id)
        else {
            return Err(invalid_savepoint(savepoint_id));
        };
        let batch_len = self.savepoints[index].retained_batch_count();
        let intent_len = self.savepoints[index].first_batch_len;
        let restored_footprint = self.savepoints[index].footprint().clone();
        let displaced = self.savepoints[index..]
            .iter()
            .position(|point| point.replaced_body.is_some())
            .map(|offset| index + offset);
        let retained_overlay = displaced
            .and_then(|position| self.savepoints[position].replaced_body.as_ref())
            .map_or(&self.overlay, |body| &body.overlay);
        // Normalization can rekey retained input batches after a savepoint.
        // Rebuild from the current retained prefix before changing any live state;
        // unchanged generations restore the exact shared physical index instead.
        let restored_index = if self.savepoints[index].normalization_generation
            == retained_overlay.normalization_generation
        {
            self.savepoints[index].index.clone()
        } else {
            retained_overlay
                .prefix_index(batch_len, intent_len)
                .map_err(super::RelationalTransactionStagingDenial::into_conflict)?
        };
        let carried_projection = (self.savepoints[index].normalization_generation
            == retained_overlay.normalization_generation)
            .then(|| self.savepoints[index].effective_records.clone());
        let replaced_batches = displaced.map(|position| {
            let previous = self.savepoints[position]
                .replaced_body
                .take()
                .expect("first displaced body found");
            self.pending_symbols = previous.pending_symbols;
            std::mem::replace(&mut self.overlay, previous.overlay).batches
        });
        let mut revised = Vec::new();
        let transaction = &mut **self;
        if let Some(first) = transaction.overlay.batches.first_mut() {
            if batch_len != 0 {
                revised.extend(first.intents.drain(intent_len..));
                let last = displaced.unwrap_or(transaction.savepoints.len() - 1);
                for point in transaction.savepoints[index..=last].iter_mut().rev() {
                    for (slot, mut prior) in point.revisions.drain(..).rev() {
                        if slot < intent_len {
                            super::authoring_batch::restore_authored_fields(
                                &mut first.intents[slot],
                                &mut prior,
                            );
                            revised.push(prior);
                        }
                    }
                }
            }
        }
        let drained = self.overlay.truncate_batches(batch_len, restored_index);
        self.overlay.effective_records = carried_projection.unwrap_or_default();
        self.content = self.savepoints[index].content.clone();
        self.footprint = restored_footprint;
        self.has_direct_reads = self.savepoints[index].has_direct_reads;
        self.last_merged_plan = None;
        self.savepoints.truncate(index);
        let effects = drained
            .into_iter()
            .chain(replaced_batches.into_iter().flatten())
            .flat_map(|batch| batch.intents.into_iter())
            .chain(revised)
            .filter_map(|intent| intent.rollback_effect())
            .collect::<Vec<_>>();
        let summary = RollbackSummary::from_effects(&effects);
        Ok(RollbackOutcome {
            transaction_id: self.transaction_id,
            summary,
            effects,
        })
    }
}

#[derive(Debug)]
struct DisplacedBody {
    overlay: super::DetachedRelationalTransactionOverlay,
    pending_symbols: Option<crate::runtime::PendingSymbolMeanings>,
}

fn invalid_savepoint(savepoint_id: SavepointId) -> CommitConflict {
    CommitConflict::new(ConflictClass::InvalidSavepoint { savepoint_id })
}
