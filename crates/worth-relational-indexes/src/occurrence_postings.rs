//! Inverse entity-to-occurrence postings backed by the original execution grants.
use crate::contracts::identity::data::EntityId;
use std::collections::BTreeSet;
use worth_execution::{
    ExecutionOrderedMap, ExecutionOrderedMapDenial, ExecutionRequest, MapKernelStop,
    WorkCeilingDenial,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OccurrenceCompletenessDenial {
    MissingChangedRecords,
    MissingOccurrence(EntityId),
}

#[derive(Clone, Default)]
pub struct OccurrencePostings {
    entities: ExecutionOrderedMap<EntityId, ExecutionOrderedMap<EntityId, ()>>,
}
impl OccurrencePostings {
    pub fn entries_for_entity(&self, entity: EntityId) -> impl Iterator<Item = &EntityId> {
        self.entities
            .get(&entity)
            .into_iter()
            .flat_map(|entries| entries.keys())
    }

    pub fn entity_count(&self) -> usize {
        self.entities.len()
    }

    /// Verify that the prepared row set covers changed rows and every
    /// occurrence depending on a changed record. `changed_records` is the
    /// original, ascending record roster from the change owner.
    pub fn check_complete_inputs<E: From<OccurrenceCompletenessDenial>>(
        &self,
        changed_rows: impl IntoIterator<Item = EntityId>,
        changed_records: Option<&[EntityId]>,
        has_entry: impl Fn(EntityId) -> bool,
        changed_keys: &BTreeSet<EntityId>,
        checkpoint: impl Fn(u64) -> Result<(), E>,
    ) -> Result<(), E> {
        let Some(changed_records) = changed_records else {
            return Err(OccurrenceCompletenessDenial::MissingChangedRecords.into());
        };
        for row in changed_rows {
            checkpoint(1)?;
            if has_entry(row) && !changed_keys.contains(&row) {
                return Err(OccurrenceCompletenessDenial::MissingOccurrence(row).into());
            }
        }
        if changed_records.len() <= self.entities.len() {
            for &entity in changed_records {
                checkpoint(1)?;
                self.check_entity_dependents(entity, changed_keys, &checkpoint)?;
            }
        } else {
            for &entity in self.entities.keys() {
                checkpoint(1)?;
                if changed_records.binary_search(&entity).is_ok() {
                    self.check_entity_dependents(entity, changed_keys, &checkpoint)?;
                }
            }
        }
        Ok(())
    }

    fn check_entity_dependents<E: From<OccurrenceCompletenessDenial>>(
        &self,
        entity: EntityId,
        changed_keys: &BTreeSet<EntityId>,
        checkpoint: &impl Fn(u64) -> Result<(), E>,
    ) -> Result<(), E> {
        for key in self.entries_for_entity(entity) {
            checkpoint(1)?;
            if !changed_keys.contains(key) {
                return Err(OccurrenceCompletenessDenial::MissingOccurrence(*key).into());
            }
        }
        Ok(())
    }

    pub fn insert_entry(
        &mut self,
        entry: EntityId,
        dependencies: impl IntoIterator<Item = EntityId>,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<(), ExecutionOrderedMapDenial> {
        self.change_entry(entry, dependencies, *execution, PostingChange::Insert)
    }

    pub fn remove_entry(
        &mut self,
        entry: EntityId,
        dependencies: impl IntoIterator<Item = EntityId>,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<(), ExecutionOrderedMapDenial> {
        self.change_entry(entry, dependencies, *execution, PostingChange::Remove)
    }

    fn change_entry(
        &mut self,
        entry: EntityId,
        dependencies: impl IntoIterator<Item = EntityId>,
        execution: ExecutionRequest<'_, '_>,
        change: PostingChange,
    ) -> Result<(), ExecutionOrderedMapDenial> {
        let mut staged = self.entities.clone();
        let mut edited = None;
        let outcome = execution.run_native_with_checkpoint(|context| {
            edited = Some((|| {
                for entity in dependencies {
                    let live = if context.has_accounting() {
                        context.checkpoint(1)
                    } else {
                        context.poll()
                    };
                    live.map_err(|stop| {
                        ExecutionOrderedMapDenial::Request(WorkCeilingDenial::Stopped(stop))
                    })?;
                    let mut entries = staged.get(&entity).cloned().unwrap_or_default();
                    match change {
                        PostingChange::Insert if !entries.contains_key(&entry) => {
                            entries.insert_cloned_native_for_request(&entry, &(), execution)?;
                        }
                        PostingChange::Remove
                            if entries.remove_for_request(&entry, execution)? => {}
                        PostingChange::Insert | PostingChange::Remove => continue,
                    }
                    if entries.is_empty() {
                        staged.remove_for_request(&entity, execution)?;
                    } else {
                        staged.insert_cloned_native_for_request(&entity, &entries, execution)?;
                    }
                }
                Ok(())
            })());
        });
        match (outcome, edited) {
            (Ok(_), Some(Ok(()))) => {
                self.entities = staged;
                Ok(())
            }
            (Ok(_), Some(Err(cause)))
            | (Err(WorkCeilingDenial::Stopped(MapKernelStop::NestedStopped)), Some(Err(cause))) => {
                Err(cause)
            }
            (Err(cause), _) => Err(ExecutionOrderedMapDenial::Request(cause)),
            (Ok(_), None) => unreachable!("completed occurrence edit callback"),
        }
    }
}

#[derive(Clone, Copy)]
enum PostingChange {
    Insert,
    Remove,
}
