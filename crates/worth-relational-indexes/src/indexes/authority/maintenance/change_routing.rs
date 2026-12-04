//! Per-refresh kind routing, derived once from both authoritative views.
use super::root_view::IndexRootView;
use super::{changes::ChangedRecords, record_metadata, work::MaintenanceWork};
use crate::contracts::identity::data::primitives::KindId;
use crate::contracts::identity::data::record_ids::{EntityId, RelationId};
use crate::contracts::indexes::data::maintenance::DerivedIndexMaintenanceDenialKind as Denial;
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(super) struct EntityChange {
    pub(super) id: EntityId,
    pub(super) old: Option<KindId>,
    pub(super) new: Option<KindId>,
}

#[derive(Clone, Copy)]
pub(super) struct RelationChange {
    pub(super) id: RelationId,
}

#[derive(Default)]
pub struct ChangeRouting {
    entities: BTreeMap<KindId, Vec<EntityChange>>,
    relations: BTreeMap<KindId, Vec<RelationChange>>,
}

impl ChangeRouting {
    pub(super) fn classify(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        changes: &ChangedRecords,
        before: Option<&IndexRootView>,
        after: &IndexRootView,
        work: &mut MaintenanceWork,
    ) -> Result<Self, Denial> {
        if before.is_some() {
            return Self::from_change(
                after
                    .root()
                    .commit_change()
                    .ok_or(Denial::ColdReconstructionRequired)?,
                work,
            );
        }
        let mut routed = Self {
            entities: BTreeMap::new(),
            relations: BTreeMap::new(),
        };
        for id in &changes.entities {
            let old = record_metadata::entity_kind(execution, before, *id, work)?;
            let new = record_metadata::entity_kind(execution, Some(after), *id, work)?;
            let change = EntityChange { id: *id, old, new };
            for kind in old.into_iter().chain(new.filter(|kind| Some(*kind) != old)) {
                insert(&mut routed.entities, kind, change, work)?;
            }
        }
        for id in &changes.relations {
            let old = record_metadata::relation(execution, before, *id, work)?;
            let new = record_metadata::relation(execution, Some(after), *id, work)?;
            let change = RelationChange { id: *id };
            let old_kind = old.map(|r| r.kind);
            for kind in old_kind
                .into_iter()
                .chain(new.map(|r| r.kind).filter(|kind| Some(*kind) != old_kind))
            {
                insert(&mut routed.relations, kind, change, work)?;
            }
        }
        Ok(routed)
    }

    fn from_change(
        change: &worth_relational_branch::internal_port::branch::maintenance::CommitChange,
        work: &mut MaintenanceWork,
    ) -> Result<Self, Denial> {
        use crate::contracts::storage::data::read_records::RecordLifecycleState;
        use crate::contracts::transactions::data::primitives::RecordRef;
        let mut routed = Self {
            entities: BTreeMap::new(),
            relations: BTreeMap::new(),
        };
        for (_, partition) in change.partitions() {
            for record in partition.records() {
                work.charge(1)?;
                let mut identities = Vec::new();
                for state in record.before.iter().chain(&record.after) {
                    if !identities.contains(&state.record) {
                        work.grow_vec(&mut identities)?;
                        identities.push(state.record.clone());
                    }
                }
                for id in identities {
                    let old = record.before.as_ref().filter(|state| state.record == id);
                    let new = record.after.as_ref().filter(|state| state.record == id);
                    match id {
                        RecordRef::Entity(id) => {
                            let old = old
                                .filter(|state| state.lifecycle == RecordLifecycleState::Live)
                                .map(|state| state.kind);
                            let new = new
                                .filter(|state| state.lifecycle == RecordLifecycleState::Live)
                                .map(|state| state.kind);
                            for kind in old.into_iter().chain(new.filter(|kind| Some(*kind) != old))
                            {
                                insert(
                                    &mut routed.entities,
                                    kind,
                                    EntityChange { id, old, new },
                                    work,
                                )?;
                            }
                        }
                        RecordRef::Relation(id) => {
                            let visible = |state: &&worth_relational_storage::internal_port::storage::substrate::maintenance::partition_change::RecordChangeState| matches!(state.lifecycle, RecordLifecycleState::Live | RecordLifecycleState::RetainedDanglingForAudit);
                            let old = old.filter(visible).map(|state| state.kind);
                            let new = new.filter(visible).map(|state| state.kind);
                            for kind in old.into_iter().chain(new.filter(|kind| Some(*kind) != old))
                            {
                                insert(&mut routed.relations, kind, RelationChange { id }, work)?;
                            }
                        }
                    }
                }
            }
        }
        Ok(routed)
    }

    pub(super) fn for_candidate(
        before: &worth_relational_branch::internal_port::branch::structural_state::StructuralStateView<'_>,
        after: &worth_relational_branch::internal_port::branch::structural_state::StructuralStateView<'_>,
        working: &worth_relational_storage::internal_port::storage::overlay::working_state::WorkingState,
        work: &mut MaintenanceWork<'_, '_, '_>,
    ) -> Result<Self, Denial> {
        let mut routing = Self::default();
        for (&partition, journal) in working.mutation_journal().iter() {
            for &slot in &journal.entity_slots {
                work.charge(1)?;
                let old = before.entity_metadata_for_slot(partition, slot);
                let new = after.entity_metadata_for_slot(partition, slot);
                if let Some(old) = &old {
                    insert(
                        &mut routing.entities,
                        old.kind_id,
                        EntityChange {
                            id: old.entity_id,
                            old: Some(old.kind_id),
                            new: new
                                .as_ref()
                                .filter(|new| new.entity_id == old.entity_id)
                                .map(|new| new.kind_id),
                        },
                        work,
                    )?;
                }
                if let Some(new) = new
                    && old.is_none_or(|old| old.entity_id != new.entity_id)
                {
                    insert(
                        &mut routing.entities,
                        new.kind_id,
                        EntityChange {
                            id: new.entity_id,
                            old: None,
                            new: Some(new.kind_id),
                        },
                        work,
                    )?;
                }
            }
            for &slot in &journal.relation_slots {
                work.charge(1)?;
                let old = before.relation_metadata_for_slot(partition, slot);
                let new = after.relation_metadata_for_slot(partition, slot);
                if let Some(old) = &old {
                    insert(
                        &mut routing.relations,
                        old.kind_id,
                        RelationChange {
                            id: old.relation_id,
                        },
                        work,
                    )?;
                }
                if let Some(new) = new
                    && old.is_none_or(|old| {
                        old.relation_id != new.relation_id || old.kind_id != new.kind_id
                    })
                {
                    insert(
                        &mut routing.relations,
                        new.kind_id,
                        RelationChange {
                            id: new.relation_id,
                        },
                        work,
                    )?;
                }
            }
        }
        Ok(routing)
    }

    pub(super) fn entity_changes(&self) -> impl Iterator<Item = &EntityChange> {
        self.entities.values().flatten()
    }

    pub(super) fn kinds(&self) -> impl Iterator<Item = (KindId, bool)> + '_ {
        self.entities
            .keys()
            .map(|kind| (*kind, true))
            .chain(self.relations.keys().map(|kind| (*kind, false)))
    }

    pub(super) fn entities(
        &self,
        kind: KindId,
        work: &mut MaintenanceWork,
    ) -> Result<&[EntityChange], Denial> {
        work.lookup(self.entities.len(), 1)?;
        work.charge(1)?;
        Ok(self.entities.get(&kind).map_or(&[], Vec::as_slice))
    }

    pub(super) fn relations(
        &self,
        kind: KindId,
        work: &mut MaintenanceWork,
    ) -> Result<&[RelationChange], Denial> {
        work.lookup(self.relations.len(), 1)?;
        work.charge(1)?;
        Ok(self.relations.get(&kind).map_or(&[], Vec::as_slice))
    }
}

fn insert<T>(
    map: &mut BTreeMap<KindId, Vec<T>>,
    kind: KindId,
    change: T,
    work: &mut MaintenanceWork,
) -> Result<(), Denial> {
    work.charge(1)?;
    work.ordered::<KindId, Vec<T>>(map.len(), 1, 0)?;
    let records = map.entry(kind).or_default();
    work.grow_vec(records)?;
    records.push(change);
    Ok(())
}
