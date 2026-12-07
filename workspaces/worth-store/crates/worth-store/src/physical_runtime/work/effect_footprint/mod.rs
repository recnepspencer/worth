//! Exact physical effect keys, lowered to the artifact locks the instance
//! executor takes. Empty coordinate lists are not footprints.

mod artifact_locks;
mod lowering;

pub(in crate::physical_runtime) use artifact_locks::lower_artifact_locks;
use lowering::lower_effect_footprint;

use worth_store_physical_format::{PhysicalWorkObligationIdentity, RecordArtifactFile};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PhysicalEffectAccess {
    Read,
    /// A durability barrier over bytes already written. It changes no byte a
    /// reader observes, so it overlaps reads and other barriers, and still
    /// excludes every writer and removal of the same artifact.
    Synchronize,
    Write,
}

impl PhysicalEffectAccess {
    /// Whether the access changes bytes another effect could observe.
    const fn mutates(self) -> bool {
        matches!(self, Self::Write)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PhysicalEffectKey {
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
