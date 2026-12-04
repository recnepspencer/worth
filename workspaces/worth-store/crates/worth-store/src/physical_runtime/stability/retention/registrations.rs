use std::sync::{Arc, Mutex};

use worth_store_physical_format::{DurablePhysicalRootManifest, RootPublicationCell};

use super::super::{
    PhysicalProtectedRootObservation, PhysicalReadProtectionDenial, PhysicalReadProtectionPolicy,
};
use super::{PhysicalReadProtectionObservation, PhysicalRootReadLease};
use crate::physical_runtime::{
    lifecycle::{LifecycleState, ObservedLifecyclePhase},
    RuntimeIdentity,
};

mod capture;
mod counted_map;
use counted_map::CountedMap;
mod reach_projection;
mod reclaim_guard;
mod retained_snapshot;
mod retirement;
mod terminal_head_hold;
pub(in crate::physical_runtime) use terminal_head_hold::TerminalHeadNoReaderOrRecoveryHold;

pub(in crate::physical_runtime) struct RootProtectionRegistry {
    runtime: RuntimeIdentity,
    lifecycle: Arc<LifecycleState>,
    policy: PhysicalReadProtectionPolicy,
    state: Mutex<Registrations>,
    /// Durable root pins; consulted after the registration lock is released.
    pins: super::root_pins::RootPinTable,
}

struct Registrations {
    revoked: bool,
    slots: Vec<RegistrationSlot>,
    free: Option<usize>,
    roots: CountedMap<u64, ProtectedRoot>,
    inline_tails: CountedMap<(u64, u64), u32>,
    live: u32,
    acquisitions: u64,
    releases: u64,
}

struct RegistrationSlot {
    root: Option<RootPublicationCell>,
    owners: u64,
    next_free: Option<usize>,
}

struct ProtectedRoot {
    manifest: DurablePhysicalRootManifest,
    acquisitions: u32,
}

impl RootProtectionRegistry {
    pub(in crate::physical_runtime) fn acquisition_capacity(&self) -> usize {
        self.policy.acquisitions().get() as usize
    }

    pub(in crate::physical_runtime::stability) fn admit(
        policy: PhysicalReadProtectionPolicy,
        runtime: RuntimeIdentity,
        lifecycle: Arc<LifecycleState>,
    ) -> Result<Self, PhysicalReadProtectionDenial> {
        let capacity = usize::try_from(policy.acquisitions().get())
            .map_err(|_| PhysicalReadProtectionDenial::MetadataUnavailable)?;
        let mut slots = Vec::new();
        slots
            .try_reserve_exact(capacity)
            .map_err(|_| PhysicalReadProtectionDenial::MetadataUnavailable)?;
        for index in 0..capacity {
            slots.push(RegistrationSlot {
                root: None,
                owners: 0,
                next_free: (index + 1 < capacity).then_some(index + 1),
            });
        }
        Ok(Self {
            runtime,
            lifecycle,
            policy,
            state: Mutex::new(Registrations {
                revoked: false,
                slots,
                free: Some(0),
                roots: CountedMap::default(),
                inline_tails: CountedMap::default(),
                live: 0,
                acquisitions: 0,
                releases: 0,
            }),
            pins: super::root_pins::RootPinTable::default(),
        })
    }

    pub(in crate::physical_runtime) fn pins(&self) -> &super::root_pins::RootPinTable {
        &self.pins
    }

    pub(super) fn share(&self, slot: usize, root: RootPublicationCell) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let entry = &mut state.slots[slot];
        assert_eq!(
            entry.root,
            Some(root),
            "a live lease keeps its registration slot"
        );
        entry.owners = entry
            .owners
            .checked_add(1)
            .expect("read lease owner count exhausted");
    }

    pub(super) fn release(&self, slot: usize, root: RootPublicationCell) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Self::release_registered(&mut state, slot, root);
    }

    fn release_registered(state: &mut Registrations, slot: usize, root: RootPublicationCell) {
        let entry = &mut state.slots[slot];
        assert_eq!(
            entry.root,
            Some(root),
            "only the slot's live lease may release it"
        );
        entry.owners -= 1;
        if entry.owners != 0 {
            return;
        }
        let generation = root.generation().get();
        let exhausted = {
            let protected = state
                .roots
                .get_mut(&generation)
                .expect("live registration has indexed root");
            protected.acquisitions -= 1;
            (protected.acquisitions == 0).then(|| inline_tail(&protected.manifest))
        };
        if let Some(tail) = exhausted {
            if let Some(tail) = tail {
                let count = state.inline_tails.get_mut(&tail);
                let remaining = count.expect("protected tail stays indexed while its root is live");
                *remaining -= 1;
                if *remaining == 0 {
                    state.inline_tails.remove(&tail);
                }
            }
            state.roots.remove(&generation);
        }
        state.slots[slot] = RegistrationSlot {
            root: None,
            owners: 0,
            next_free: state.free,
        };
        state.free = Some(slot);
        state.live -= 1;
        state.releases = state.releases.saturating_add(1);
    }

    pub(super) fn require_live(
        &self,
        binding: PhysicalProtectedRootObservation,
    ) -> Result<(), PhysicalReadProtectionDenial> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        self.require_live_state(&state, binding)
    }

    pub(super) fn try_require_live(
        &self,
        binding: PhysicalProtectedRootObservation,
    ) -> Result<(), crate::physical_runtime::PhysicalCheckpointReadProtectionDenial> {
        use crate::physical_runtime::PhysicalCheckpointReadProtectionDenial as Failure;
        let state = match self.state.try_lock() {
            Ok(state) => state,
            Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return Err(Failure::Busy),
        };
        self.require_live_state(&state, binding)
            .map_err(Failure::Protection)
    }

    fn require_live_state(
        &self,
        state: &Registrations,
        binding: PhysicalProtectedRootObservation,
    ) -> Result<(), PhysicalReadProtectionDenial> {
        let lifecycle = self.lifecycle.snapshot();
        if state.revoked
            || lifecycle.phase != ObservedLifecyclePhase::RecordServing
            || lifecycle.generation != binding.lifecycle()
        {
            Err(PhysicalReadProtectionDenial::Revoked)
        } else {
            Ok(())
        }
    }

    pub(in crate::physical_runtime::stability) fn revoke(&self) {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .revoked = true;
    }

    pub(super) fn observation(&self) -> PhysicalReadProtectionObservation {
        let state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        PhysicalReadProtectionObservation::new(
            self.policy,
            state.live,
            state.roots.len() as u32,
            state.acquisitions,
            state.releases,
            state
                .roots
                .probes()
                .saturating_add(state.inline_tails.probes()),
            state
                .roots
                .examined()
                .saturating_add(state.inline_tails.examined()),
            state.revoked
                || self.lifecycle.snapshot().phase != ObservedLifecyclePhase::RecordServing,
        )
    }

    pub(super) fn root_acquisitions(&self, binding: PhysicalProtectedRootObservation) -> u32 {
        if binding.runtime() != self.runtime {
            return 0;
        }
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state
            .roots
            .get(&binding.root().generation().get())
            .filter(|root| root.manifest.root_cell() == binding.root())
            .map_or(0, |root| root.acquisitions)
    }
}

fn inline_tail(root: &DurablePhysicalRootManifest) -> Option<(u64, u64)> {
    root.last_inline_segment()
        .map(|cell| (cell.segment_id().get(), cell.generation().get()))
}
