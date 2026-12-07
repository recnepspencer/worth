//! Exact physical effect keys. Empty coordinate lists are not footprints.

mod admission;
mod artifact_locks;
#[cfg(test)]
mod candidate_synchronization_tests;
mod intersection;
mod lowering;
#[cfg(test)]
mod tests;

pub(in crate::physical_runtime) use admission::{
    PhysicalEffectAdmission, PhysicalEffectAdmissionDenial, PhysicalEffectAdmissionLease,
};
pub(in crate::physical_runtime) use artifact_locks::lower_artifact_locks;
pub(in crate::physical_runtime) use intersection::{effect_relation, shares_coordination_identity};
pub(in crate::physical_runtime) use lowering::lower_effect_footprint;

use worth_store_physical_format::store_namespace::StableStoreIdentity;
use worth_store_physical_format::{PhysicalWorkObligationIdentity, RecordArtifactFile};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum PhysicalEffectAccess {
    Read,
    /// A durability barrier over bytes already written. It changes no byte a
    /// reader observes, so it overlaps reads and other barriers, and still
    /// excludes every writer and removal of the same artifact.
    Synchronize,
    Write,
}

impl PhysicalEffectAccess {
    /// Whether the access changes bytes another effect could observe.
    pub(in crate::physical_runtime) const fn mutates(self) -> bool {
        matches!(self, Self::Write)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum PhysicalEffectKey {
    Range {
        artifact: RecordArtifactFile,
        start: u64,
        end: u64,
        access: PhysicalEffectAccess,
    },
    WholeArtifact {
        artifact: RecordArtifactFile,
        access: PhysicalEffectAccess,
    },
    DeleteArtifact {
        artifact: RecordArtifactFile,
    },
    Wal {
        segment: u64,
        generation: u64,
        start: u64,
        end: u64,
        access: PhysicalEffectAccess,
    },
    DeleteWal {
        segment: u64,
        generation: u64,
    },
    Allocator {
        generation: u64,
        block: Option<u64>,
    },
    /// One step of a root publication. A candidate synchronization declares
    /// `Synchronize`, so the synchronizations of one publication overlap
    /// each other; catalog replacement and namespace synchronization declare
    /// `Write` and exclude every other step.
    RootPublication {
        access: PhysicalEffectAccess,
    },
    Namespace,
    Checkpoint {
        start: u64,
        end: u64,
        whole: bool,
        access: PhysicalEffectAccess,
    },
    Obligation {
        identity: PhysicalWorkObligationIdentity,
        access: PhysicalEffectAccess,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::physical_runtime) struct PhysicalEffectFootprint {
    store: StableStoreIdentity,
    keys: Box<[PhysicalEffectKey]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum PhysicalEffectRelation {
    Disjoint,
    /// The effects overlap, but neither changes bytes the other observes.
    SharedRead,
    Conflict,
}

impl PhysicalEffectFootprint {
    pub(in crate::physical_runtime) fn new(
        store: StableStoreIdentity,
        keys: Vec<PhysicalEffectKey>,
    ) -> Self {
        assert!(
            !keys.is_empty(),
            "an admitted physical effect names at least one coordination key"
        );
        Self {
            store,
            keys: keys.into_boxed_slice(),
        }
    }

    pub(in crate::physical_runtime) const fn store(&self) -> StableStoreIdentity {
        self.store
    }

    pub(in crate::physical_runtime) fn keys(&self) -> &[PhysicalEffectKey] {
        &self.keys
    }
}
