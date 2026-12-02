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
    index_probes: u64,
    examined_entries: u64,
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
        let root_bound = policy.roots().get().min(policy.acquisitions().get()) as usize;
        let roots = CountedMap::with_capacity(root_bound)?;
        let inline_tails = CountedMap::with_capacity(root_bound)?;
        Ok(Self {
            runtime,
            lifecycle,
            policy,
            state: Mutex::new(Registrations {
                revoked: false,
                slots,
                free: Some(0),
                roots,
                inline_tails,
                live: 0,
                acquisitions: 0,
                releases: 0,
                index_probes: 0,
                examined_entries: 0,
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
        state.index_probes = state.index_probes.saturating_add(1);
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
            state.index_probes = state.index_probes.saturating_add(1);
            if let Some(tail) = tail {
                let (visited, count) = state.inline_tails.consult(&tail);
                let count = count.copied();
                state.examined_entries = state.examined_entries.saturating_add(visited);
                let remaining =
                    count.expect("protected tail stays indexed while its root is live") - 1;
                if remaining == 0 {
                    state.inline_tails.remove(&tail);
                } else {
                    state.inline_tails.insert(tail, remaining);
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
            state.index_probes,
            state.examined_entries,
            state.revoked
                || self.lifecycle.snapshot().phase != ObservedLifecyclePhase::RecordServing,
        )
    }

    pub(super) fn root_acquisitions(&self, binding: PhysicalProtectedRootObservation) -> u32 {
        if binding.runtime() != self.runtime {
            return 0;
        }
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (visited, root) = state.roots.consult(&binding.root().generation().get());
        let acquisitions = root
            .filter(|root| root.manifest.root_cell() == binding.root())
            .map_or(0, |root| root.acquisitions);
        state.examined_entries = state.examined_entries.saturating_add(visited);
        acquisitions
    }
}

fn inline_tail(root: &DurablePhysicalRootManifest) -> Option<(u64, u64)> {
    root.last_inline_segment()
        .map(|cell| (cell.segment_id().get(), cell.generation().get()))
}

mod counted {
    use std::collections::HashMap;

    use super::PhysicalReadProtectionDenial;

    /// Map whose reads count each consulted key. The stored entries are private,
    /// so a caller cannot walk every key without a counting scan. Keys are also
    /// kept in order, so a range query is one probe of that ordered index.
    pub(super) struct CountedMap<K, V> {
        entries: HashMap<K, V>,
        ordered: Vec<K>,
    }

    impl<K: Eq + Ord + Copy + std::hash::Hash, V> CountedMap<K, V> {
        pub(super) fn with_capacity(capacity: usize) -> Result<Self, PhysicalReadProtectionDenial> {
            let mut entries = HashMap::new();
            entries
                .try_reserve(capacity)
                .map_err(|_| PhysicalReadProtectionDenial::MetadataUnavailable)?;
            let mut ordered = Vec::new();
            ordered
                .try_reserve_exact(capacity)
                .map_err(|_| PhysicalReadProtectionDenial::MetadataUnavailable)?;
            Ok(Self { entries, ordered })
        }

        pub(super) fn consult<'a>(&'a self, key: &K) -> (u64, Option<&'a V>) {
            (1, self.entries.get(key))
        }

        pub(super) fn contains(&self, key: &K) -> (u64, bool) {
            let (visited, value) = self.consult(key);
            (visited, value.is_some())
        }

        /// The least stored key in `range`: one probe of the ordered index,
        /// however many keys are stored.
        pub(super) fn first_in(&self, range: impl std::ops::RangeBounds<K>) -> (u64, Option<K>) {
            use std::ops::Bound;
            let start = match range.start_bound() {
                Bound::Included(start) => self.ordered.partition_point(|key| key < start),
                Bound::Excluded(start) => self.ordered.partition_point(|key| key <= start),
                Bound::Unbounded => 0,
            };
            (
                1,
                self.ordered
                    .get(start)
                    .copied()
                    .filter(|key| range.contains(key)),
            )
        }

        pub(super) fn any_entry(&self, mut matches: impl FnMut(&K, &V) -> bool) -> (u64, bool) {
            let visited = self.entries.len() as u64;
            (
                visited,
                self.entries.iter().any(|(key, value)| matches(key, value)),
            )
        }

        pub(super) fn len(&self) -> usize {
            self.entries.len()
        }

        pub(super) fn get_mut(&mut self, key: &K) -> Option<&mut V> {
            self.entries.get_mut(key)
        }

        /// The stored value for `key`, inserting `insert()` first if absent.
        pub(super) fn get_or_insert_with(&mut self, key: K, insert: impl FnOnce() -> V) -> &mut V {
            if !self.entries.contains_key(&key) {
                self.insert(key, insert());
            }
            self.entries.get_mut(&key).expect("key was just stored")
        }

        pub(super) fn insert(&mut self, key: K, value: V) -> Option<V> {
            let previous = self.entries.insert(key, value);
            if previous.is_none() {
                let at = self.ordered.partition_point(|stored| *stored < key);
                self.ordered.insert(at, key);
            }
            previous
        }

        pub(super) fn remove(&mut self, key: &K) -> Option<V> {
            let removed = self.entries.remove(key)?;
            let at = self.ordered.partition_point(|stored| stored < key);
            self.ordered.remove(at);
            Some(removed)
        }
    }
}

use counted::CountedMap;
