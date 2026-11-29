//! Retained publication interests keep their original admission backing.
use std::{collections::BTreeSet, sync::Arc};
use worth_execution::{
    ExecutionAllocationDenial, ExecutionMemoryReservation, ExecutionRequest, MapKernelStop,
};
use worth_relational::facade::{
    identity::EntityId,
    publication::{CommitTouchEntities, CommitTouchInterest},
};

#[derive(Clone, Default)]
pub struct BridgeRetainedTouchScope {
    entries: Option<Arc<RetainedRecords>>,
    all_commits: bool,
}

struct RetainedRecords {
    entities: BTreeSet<EntityId>,
    _memory: Option<ExecutionMemoryReservation>,
}

#[derive(Debug)]
pub enum BridgeRetainedTouchScopeDenial {
    Capacity,
    Request(MapKernelStop),
    Allocation(ExecutionAllocationDenial),
}

impl BridgeRetainedTouchScope {
    pub fn extend(
        execution: &ExecutionRequest<'_, '_>,
        predecessor: Option<&Self>,
        incoming: impl Iterator<Item = EntityId>,
        all_commits: bool,
        maximum_records: Option<usize>,
    ) -> Result<Self, BridgeRetainedTouchScopeDenial> {
        use BridgeRetainedTouchScopeDenial::{Allocation, Capacity, Request};
        execution.check_live().map_err(Request)?;
        let previous = predecessor.map(Self::entities);
        let maximum = previous
            .map_or(0, BTreeSet::len)
            .checked_add(incoming.size_hint().1.ok_or(Capacity)?)
            .ok_or(Capacity)?;
        // An insertion can grow the backing by one full B-tree node.
        let node = 11 * size_of::<EntityId>() + 12 * size_of::<usize>() + 64;
        let bytes = maximum
            .checked_mul(node)
            .and_then(|bytes| {
                bytes.checked_add(size_of::<RetainedRecords>() + 4 * size_of::<usize>())
            })
            .and_then(|bytes| u64::try_from(bytes).ok())
            .ok_or(Capacity)?;
        let memory = execution.allocation_policy().reserve_memory(bytes);
        execution.check_live().map_err(Request)?;
        let memory = memory.map_err(Allocation)?;
        let mut entities = previous.cloned().unwrap_or_default();
        for entity in incoming {
            execution.check_live().map_err(Request)?;
            entities.insert(entity);
        }
        if maximum_records.is_some_and(|maximum| entities.len() > maximum) {
            return Err(Capacity);
        }
        Ok(Self {
            entries: Some(Arc::new(RetainedRecords {
                entities,
                _memory: memory,
            })),
            all_commits: all_commits || predecessor.is_some_and(|prior| prior.all_commits),
        })
    }

    pub fn interest(&self, catch_up: bool) -> CommitTouchInterest<'_> {
        let watched = CommitTouchEntities::Set(self.entities());
        if catch_up || self.all_commits {
            CommitTouchInterest::EveryCommit(watched)
        } else {
            CommitTouchInterest::Entities(watched)
        }
    }

    pub fn entities(&self) -> &BTreeSet<EntityId> {
        static EMPTY: BTreeSet<EntityId> = BTreeSet::new();
        self.entries
            .as_ref()
            .map_or(&EMPTY, |records| &records.entities)
    }
}
