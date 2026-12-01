//! Finite row, keyed ingress lane and retained-result storage for one installed binding.
mod allocation;
mod result_slot;
mod row_lease;
use super::occurrence::ResourceOccurrence;
use super::provider::IngressBacking;
pub(super) use result_slot::{ResourceResultReservation, RetainedResourceOutput};
pub(super) use row_lease::ResourceRowLease;
use std::sync::{Arc, Mutex};
use worth_execution::{ExecutionArray, ExecutionMemoryReservation};
use worth_runtime_bridge::facade::LoweredBridgeAsyncSourceDeclaration;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ResourceRowKey {
    index: usize,
    generation: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ResourceStorageDenial {
    LiveCapacity,
    RowCapacity,
    RetainedResultCapacity,
    ExpiredOccurrence,
    Busy,
    CleanupPending,
    RecoveryHandoffRequired,
}

#[derive(Clone, Copy)]
pub(super) struct ResourceIngressIndex(usize);

pub(super) struct ResourceIngressLane {
    ingress: Arc<IngressBacking>,
    next_free: Mutex<Option<usize>>,
}

/// Authored Signal key for one row. The live ingress budget is independent
/// of this identity, so retaining a result cannot reserve a provider lane.
pub(super) struct KeyedResourceSource {
    pub(super) declaration: LoweredBridgeAsyncSourceDeclaration,
    pub(super) description: worth_runtime_bridge::facade::BridgeOwnedAsyncDeclarationDescription,
}

struct RowSlot {
    generation: u64,
    next_free: Option<usize>,
    branch: Option<worth_runtime_world::facade::ProductBranchIncarnation>,
    abandoned: bool,
    occurrence: Option<ResourceOccurrence>,
}

struct ResultSlot {
    next_free: Option<usize>,
    owner: Option<ResourceRowKey>,
}

struct FreeSlots {
    row: Option<usize>,
    lane: Option<usize>,
    result: Option<usize>,
}

pub(super) struct ResourceStorage {
    lanes: ExecutionArray<ResourceIngressLane>,
    sources: ExecutionArray<KeyedResourceSource>,
    rows: ExecutionArray<Mutex<RowSlot>>,
    results: ExecutionArray<Mutex<ResultSlot>>,
    free: Mutex<FreeSlots>,
    _funding: Option<ExecutionMemoryReservation>,
}

impl ResourceStorage {
    /// Used only by the existing explicit runtime-close owner. Busy and
    /// abandoned/recovery rows stay allocated and must block that close.
    pub(in crate::domain_computation::primary_graph::application_resource) fn allocated_rows_retained(
        &self,
    ) -> bool {
        self.rows.iter().any(|slot| lock(slot).branch.is_some())
    }
    /// The installed pool is fixed-size. A checked-out payload still owns
    /// its row and therefore still blocks its exact branch.
    pub(super) fn retains_branch(
        &self,
        branch: worth_runtime_world::facade::ProductBranchIncarnation,
    ) -> bool {
        self.rows
            .iter()
            .any(|slot| lock(slot).branch == Some(branch))
    }

    /// Home retirement has exclusive application custody; Busy still refuses.
    pub(super) fn allocated_keys(&self) -> Vec<ResourceRowKey> {
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| {
                let slot = lock(slot);
                slot.branch.is_some().then_some(ResourceRowKey {
                    index,
                    generation: slot.generation,
                })
            })
            .collect()
    }
    pub(super) fn retains_obligation(
        &self,
        identity: worth_foundational::facade::OwnedAsyncObligationIdentity,
    ) -> bool {
        self.rows.iter().any(|slot| {
            let slot = lock(slot);
            slot.branch.is_some()
                && slot
                    .occurrence
                    .as_ref()
                    .is_none_or(|row| row.obligation == Some(identity))
        })
    }
    /// Called only after the genuine fresh action/facets have been admitted.
    /// The fixed row remains allocated while an action has its payload out.
    pub(super) fn take(
        self: &Arc<Self>,
        key: ResourceRowKey,
    ) -> Result<ResourceRowLease, ResourceStorageDenial> {
        let mut slot = lock(
            self.rows
                .get(key.index)
                .ok_or(ResourceStorageDenial::ExpiredOccurrence)?,
        );
        if !slot.branch.is_some() || slot.generation != key.generation {
            return Err(ResourceStorageDenial::ExpiredOccurrence);
        }
        let occurrence = slot.occurrence.take().ok_or(ResourceStorageDenial::Busy)?;
        Ok(ResourceRowLease::new(Arc::clone(self), key, occurrence))
    }

    /// Exact-selector reclaim is Close+Availability admitted before this call.
    /// No search, replacement selector or scope-to-row discovery is performed.
    pub(super) fn take_abandoned(
        self: &Arc<Self>,
        key: ResourceRowKey,
    ) -> Result<ResourceRowLease, ResourceStorageDenial> {
        let mut slot = lock(
            self.rows
                .get(key.index)
                .ok_or(ResourceStorageDenial::ExpiredOccurrence)?,
        );
        if !slot.branch.is_some() || slot.generation != key.generation {
            return Err(ResourceStorageDenial::ExpiredOccurrence);
        }
        if !slot.abandoned {
            return Err(ResourceStorageDenial::Busy);
        }
        let occurrence = slot.occurrence.take().ok_or(ResourceStorageDenial::Busy)?;
        // Claim is made only in the final successful handoff, so a later
        // original-request refusal leaves this occurrence reclaimable.
        Ok(ResourceRowLease::new(Arc::clone(self), key, occurrence))
    }

    pub(super) fn claim(&self, key: ResourceRowKey) -> Result<(), ResourceStorageDenial> {
        let mut slot = lock(
            self.rows
                .get(key.index)
                .ok_or(ResourceStorageDenial::ExpiredOccurrence)?,
        );
        if !slot.branch.is_some()
            || slot.generation != key.generation
            || slot.occurrence.is_some()
            || !slot.abandoned
        {
            return Err(ResourceStorageDenial::ExpiredOccurrence);
        }
        slot.abandoned = false;
        Ok(())
    }

    /// No provider, cancellation or Native transition happens on public Drop.
    pub(super) fn abandon(&self, key: ResourceRowKey) {
        let Some(slot) = self.rows.get(key.index) else {
            return;
        };
        let mut slot = lock(slot);
        if slot.branch.is_some() && slot.generation == key.generation {
            slot.abandoned = true;
        }
    }

    pub(super) fn acquire_ingress_lane(
        &self,
    ) -> Result<ResourceIngressIndex, ResourceStorageDenial> {
        let mut free = lock(&self.free);
        let index = free.lane.ok_or(ResourceStorageDenial::LiveCapacity)?;
        free.lane = lock(&self.lanes[index].next_free).take();
        Ok(ResourceIngressIndex(index))
    }

    /// Only genuine lower release and provider/queue cleanup may reach this.
    pub(super) fn ingress(&self, index: ResourceIngressIndex) -> &Arc<IngressBacking> {
        &self.lanes[index.0].ingress
    }

    pub(super) fn source(&self, key: ResourceRowKey) -> &KeyedResourceSource {
        &self.sources[key.index]
    }

    fn return_ingress_lane(&self, ResourceIngressIndex(index): ResourceIngressIndex) {
        let mut free = lock(&self.free);
        *lock(&self.lanes[index].next_free) = free.lane;
        free.lane = Some(index);
    }
}

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
