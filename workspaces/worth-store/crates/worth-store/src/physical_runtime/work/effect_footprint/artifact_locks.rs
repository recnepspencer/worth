//! The artifact locks the instance executor takes for an admitted effect.
//!
//! Effect admission decides at range precision which effects may overlap;
//! the executor's artifact locks then serialize their media calls at
//! artifact precision. Every footprint key names the artifact it touches. A
//! read, or a synchronization that changes no byte a reader observes, locks
//! it shared; every other access locks it exclusively. A WAL durability
//! barrier is an `fsync` of bytes already written, so it locks its segment
//! shared even though its footprint excludes appends to the range it makes
//! durable.
use std::hash::{DefaultHasher, Hash, Hasher};

use worth_store_physical_format::{PhysicalWorkObligationIdentity, RecordArtifactFile};

use super::{lower_effect_footprint, PhysicalEffectAccess, PhysicalEffectKey};
use crate::physical_runtime::executor::{ArtifactAccess, ArtifactId};
use crate::physical_runtime::work::{PhysicalWorkIntent, PhysicalWorkOperationFamily};

/// The physical artifact a footprint key touches.
#[derive(Hash)]
enum LockedArtifact {
    Record(RecordArtifactFile),
    Wal { segment: u64, generation: u64 },
    Allocator { generation: u64, block: Option<u64> },
    RootPublication,
    Namespace,
    Checkpoint,
    Obligation(PhysicalWorkObligationIdentity),
}

/// The artifacts `intent`'s effect locks, each with its access. Two keys of
/// one artifact may both appear; the executor locks it once, at the stronger
/// access.
pub(in crate::physical_runtime) fn lower_artifact_locks(
    intent: &PhysicalWorkIntent,
) -> Vec<(ArtifactId, ArtifactAccess)> {
    let synchronizes = intent.operation() == PhysicalWorkOperationFamily::DurabilityBarrier;
    lower_effect_footprint(intent)
        .keys()
        .iter()
        .map(|key| {
            let (artifact, access) = locked(*key);
            let access = if synchronizes {
                ArtifactAccess::Shared
            } else {
                access
            };
            (identity(&artifact), access)
        })
        .collect()
}

fn locked(key: PhysicalEffectKey) -> (LockedArtifact, ArtifactAccess) {
    match key {
        PhysicalEffectKey::Range {
            artifact, access, ..
        }
        | PhysicalEffectKey::WholeArtifact { artifact, access } => {
            (LockedArtifact::Record(artifact), lock_access(access))
        }
        PhysicalEffectKey::DeleteArtifact { artifact } => {
            (LockedArtifact::Record(artifact), ArtifactAccess::Exclusive)
        }
        PhysicalEffectKey::Wal {
            segment,
            generation,
            access,
            ..
        } => (
            LockedArtifact::Wal {
                segment,
                generation,
            },
            lock_access(access),
        ),
        PhysicalEffectKey::DeleteWal {
            segment,
            generation,
        } => (
            LockedArtifact::Wal {
                segment,
                generation,
            },
            ArtifactAccess::Exclusive,
        ),
        PhysicalEffectKey::Allocator { generation, block } => (
            LockedArtifact::Allocator { generation, block },
            ArtifactAccess::Exclusive,
        ),
        PhysicalEffectKey::RootPublication { access } => {
            (LockedArtifact::RootPublication, lock_access(access))
        }
        PhysicalEffectKey::Namespace => (LockedArtifact::Namespace, ArtifactAccess::Exclusive),
        PhysicalEffectKey::Checkpoint { access, .. } => {
            (LockedArtifact::Checkpoint, lock_access(access))
        }
        PhysicalEffectKey::Obligation { identity, access } => {
            (LockedArtifact::Obligation(identity), lock_access(access))
        }
    }
}

const fn lock_access(access: PhysicalEffectAccess) -> ArtifactAccess {
    if access.mutates() {
        ArtifactAccess::Exclusive
    } else {
        ArtifactAccess::Shared
    }
}

/// A stable identity per artifact within this process. A collision only
/// makes two artifacts share one lock, which serializes them but cannot
/// deadlock: an effect's locks are always taken in one ascending order.
fn identity(artifact: &LockedArtifact) -> ArtifactId {
    let mut hasher = DefaultHasher::new();
    artifact.hash(&mut hasher);
    ArtifactId::new(hasher.finish())
}

#[cfg(test)]
mod tests {
    use super::{identity, lock_access, LockedArtifact};
    use crate::physical_runtime::executor::ArtifactAccess;
    use crate::physical_runtime::work::effect_footprint::PhysicalEffectAccess;

    #[test]
    fn only_a_mutating_access_locks_exclusively_and_identities_are_stable() {
        assert_eq!(
            lock_access(PhysicalEffectAccess::Read),
            ArtifactAccess::Shared
        );
        assert_eq!(
            lock_access(PhysicalEffectAccess::Synchronize),
            ArtifactAccess::Shared
        );
        assert_eq!(
            lock_access(PhysicalEffectAccess::Write),
            ArtifactAccess::Exclusive
        );
        let wal = |segment| LockedArtifact::Wal {
            segment,
            generation: 1,
        };
        assert_eq!(identity(&wal(3)), identity(&wal(3)));
        assert_ne!(identity(&wal(3)), identity(&wal(4)));
        assert_ne!(
            identity(&LockedArtifact::Namespace),
            identity(&LockedArtifact::RootPublication)
        );
    }
}
