use crate::identity::data::{EntityId, RelationId};
use crate::storage::data::{EntityReadRecord, RelationReadRecord};
use crate::transactions::data::{
    CreateIntent, CreatedEntityRef, CreatedRelationRef, EntityMutationIntent,
    RelationMutationIntent,
};
use worth_relational_contracts::internal_port::mvcc::transaction::staging::RelationalTransactionStagingDenialOwnerPort as _;
use worth_relational_mutation::internal_port::mvcc::transaction::footprint_staging::RelationalTransactionFootprintOwnerPort as _;
use worth_relational_mutation::internal_port::mvcc::transaction::staged_mutations::RelationalTransactionStagedMutationsOwnerPort as _;

use super::read_projection::{
    project_entity, project_relation, RelationalTransactionRelationValue,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelationalTransactionEntityRead {
    base: Option<EntityReadRecord>,
    staged: super::RelationalTransactionStagedMutations<EntityMutationIntent>,
    effective: Option<EntityReadRecord>,
    deleted: bool,
}

impl RelationalTransactionEntityRead {
    pub fn base(&self) -> Option<&EntityReadRecord> {
        self.base.as_ref()
    }

    pub fn staged_mutations(
        &self,
    ) -> &super::RelationalTransactionStagedMutations<EntityMutationIntent> {
        &self.staged
    }

    pub fn effective(&self) -> Option<&EntityReadRecord> {
        self.effective.as_ref()
    }

    pub fn is_deleted(&self) -> bool {
        self.deleted
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelationalTransactionRelationRead {
    base: Option<RelationReadRecord>,
    staged: super::RelationalTransactionStagedMutations<RelationMutationIntent>,
    effective: Option<RelationalTransactionRelationValue>,
    deleted: bool,
}

impl RelationalTransactionRelationRead {
    pub fn base(&self) -> Option<&RelationReadRecord> {
        self.base.as_ref()
    }

    pub fn staged_mutations(
        &self,
    ) -> &super::RelationalTransactionStagedMutations<RelationMutationIntent> {
        &self.staged
    }

    pub fn effective(&self) -> Option<&RelationalTransactionRelationValue> {
        self.effective.as_ref()
    }

    pub fn is_deleted(&self) -> bool {
        self.deleted
    }
}

impl super::BranchBoundRelationalTransaction {
    pub fn observe_read_projection_work<R>(observe: impl FnOnce() -> R) -> (R, u64) {
        super::read_projection::work_observation::observe(observe)
    }

    /// Read one existing entity from the immutable exact basis and include all
    /// staged mutations for that identity in authoring order.
    pub fn read_entity(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        entity_id: EntityId,
    ) -> Result<RelationalTransactionEntityRead, super::RelationalTransactionReadDenial> {
        let transaction = &mut **self;
        transaction.has_direct_reads = true;
        transaction
            .footprint
            .admit_read(super::RelationalTransactionReadLocus::Existing(
                crate::transactions::data::RecordRef::Entity(entity_id),
            ))
            .map_err(super::RelationalTransactionStagingDenial::into_conflict)?;
        let root = transaction.basis.root_read();
        crate::authority::commit::pipeline::consult_stage(
            execution,
            crate::authority::commit::pipeline::CommitStage::TransactionRead,
        )
        .map_err(|stop| super::RelationalTransactionReadDenial::Request(stop.into()))?;
        let locus = crate::storage::residency::RegionRecordLocus::entity(entity_id);
        if let std::collections::btree_map::Entry::Vacant(entry) = transaction
            .read_leases
            .entry((entity_id.partition_id, locus))
            && let Some(lease) =
                root.demand_region_record(execution, entity_id.partition_id, locus)?
        {
            lease.admit_symbols(execution, &transaction.symbols)?;
            entry.insert(lease);
        }
        let base = transaction
            .read_leases
            .get(&(entity_id.partition_id, locus))
            .and_then(|lease| lease.entity_record(root.schema_authority().registry(), entity_id));
        let staged = transaction.overlay.staged_entity_mutations(entity_id);
        let prior = transaction.overlay.effective_records.entity(&entity_id);
        let applied = prior.map_or(0, |p| p.staged.len());
        let effective = project_entity(
            execution,
            transaction.schema_authority.as_ref(),
            prior.map_or_else(|| base.clone(), |p| p.effective.clone()),
            staged.suffix(applied),
        )?;
        let deleted = prior.is_some_and(|p| p.deleted)
            || staged
                .suffix(applied)
                .any(|i| matches!(i, EntityMutationIntent::Delete(_)));
        transaction.overlay.effective_records.insert_entity(
            entity_id,
            super::effective_records::RecordProjection {
                effective: effective.clone(),
                staged: staged.clone(),
                through_batches: transaction.overlay.batches.len(),
                deleted,
            },
        );
        Ok(RelationalTransactionEntityRead {
            base,
            staged,
            effective,
            deleted,
        })
    }

    /// Read one existing relation from the immutable exact basis and include
    /// all staged mutations for that identity in authoring order.
    pub fn read_relation(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        relation_id: RelationId,
    ) -> Result<RelationalTransactionRelationRead, super::RelationalTransactionReadDenial> {
        let transaction = &mut **self;
        transaction.has_direct_reads = true;
        transaction
            .footprint
            .admit_read(super::RelationalTransactionReadLocus::Existing(
                crate::transactions::data::RecordRef::Relation(relation_id),
            ))
            .map_err(super::RelationalTransactionStagingDenial::into_conflict)?;
        let root = transaction.basis.root_read();
        crate::authority::commit::pipeline::consult_stage(
            execution,
            crate::authority::commit::pipeline::CommitStage::TransactionRead,
        )
        .map_err(|stop| super::RelationalTransactionReadDenial::Request(stop.into()))?;
        let locus = crate::storage::residency::RegionRecordLocus::relation(relation_id);
        if let std::collections::btree_map::Entry::Vacant(entry) = transaction
            .read_leases
            .entry((relation_id.partition_id, locus))
            && let Some(lease) =
                root.demand_region_record(execution, relation_id.partition_id, locus)?
        {
            lease.admit_symbols(execution, &transaction.symbols)?;
            entry.insert(lease);
        }
        let base = transaction
            .read_leases
            .get(&(relation_id.partition_id, locus))
            .and_then(|lease| {
                lease.relation_record(root.schema_authority().registry(), relation_id)
            });
        let staged = transaction.overlay.staged_relation_mutations(relation_id);
        let prior = transaction.overlay.effective_records.relation(&relation_id);
        let applied = prior.map_or(0, |p| p.staged.len());
        let effective = project_relation(
            transaction.schema_authority.as_ref(),
            prior.map_or_else(
                || base.clone().map(RelationalTransactionRelationValue::from),
                |p| p.effective.clone(),
            ),
            staged.suffix(applied),
        )?;
        let deleted = prior.is_some_and(|p| p.deleted)
            || staged
                .suffix(applied)
                .any(|i| matches!(i, RelationMutationIntent::Delete(_)));
        transaction.overlay.effective_records.insert_relation(
            relation_id,
            super::effective_records::RecordProjection {
                effective: effective.clone(),
                staged: staged.clone(),
                through_batches: transaction.overlay.batches.len(),
                deleted,
            },
        );
        Ok(RelationalTransactionRelationRead {
            base,
            staged,
            effective,
            deleted,
        })
    }

    pub fn read_created_entity<'a>(
        &'a mut self,
        entity: &CreatedEntityRef,
    ) -> Result<
        Option<impl ExactSizeIterator<Item = &'a CreateIntent> + 'a + use<'a>>,
        super::RelationalTransactionStagingDenial,
    > {
        let entity = self.overlay.canonical_created_entity_ref(entity);
        self.has_direct_reads = true;
        self.footprint
            .admit_read(super::RelationalTransactionReadLocus::CreatedEntity(
                entity.clone(),
            ))?;
        Ok(self.overlay.created_entity(&entity))
    }

    pub fn read_created_relation<'a>(
        &'a mut self,
        relation: &CreatedRelationRef,
    ) -> Result<
        Option<impl ExactSizeIterator<Item = &'a CreateIntent> + 'a + use<'a>>,
        super::RelationalTransactionStagingDenial,
    > {
        let relation = self.overlay.canonical_created_relation_ref(relation);
        self.has_direct_reads = true;
        self.footprint
            .admit_read(super::RelationalTransactionReadLocus::CreatedRelation(
                relation.clone(),
            ))?;
        Ok(self.overlay.created_relation(&relation))
    }
}
