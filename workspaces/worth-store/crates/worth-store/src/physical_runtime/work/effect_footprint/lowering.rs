use worth_store_physical_format::{PhysicalArtifactReadTarget, RecordArtifactFile};

use super::{PhysicalEffectAccess, PhysicalEffectKey};
use crate::physical_runtime::work::{
    PhysicalCheckpointWorkAction, PhysicalRootPublicationWorkAction, PhysicalWorkIntent,
    PhysicalWorkOperationFamily, PhysicalWorkScope,
};

/// The coordination keys `intent`'s effect touches; never empty.
pub(super) fn lower_effect_footprint(intent: &PhysicalWorkIntent) -> Vec<PhysicalEffectKey> {
    let keys = lower_scope(intent.scope(), access_for(intent.operation()));
    assert!(
        !keys.is_empty(),
        "an admitted physical effect names at least one coordination key"
    );
    keys
}

fn lower_scope(scope: &PhysicalWorkScope, access: PhysicalEffectAccess) -> Vec<PhysicalEffectKey> {
    if let Some(inspection) = scope.inspection_target() {
        return vec![lower_inspection(inspection)];
    }
    if let Some(artifact) = scope.artifact_removal_target() {
        return vec![PhysicalEffectKey::DeleteArtifact { artifact }];
    }
    if let Some(artifact) = scope.artifact_target() {
        return vec![lower_named_artifact(artifact, access)];
    }
    if let Some(wal) = scope.wal_append_target() {
        return vec![PhysicalEffectKey::Wal {
            segment: wal.segment(),
            generation: wal.generation(),
            start: wal.offset(),
            end: wal.offset().saturating_add(wal.byte_count()),
            access: PhysicalEffectAccess::Write,
        }];
    }
    if let Some(barrier) = scope.wal_barrier_target() {
        return vec![PhysicalEffectKey::Wal {
            segment: barrier.segment(),
            generation: barrier.generation(),
            start: barrier.append_offset(),
            end: barrier
                .append_offset()
                .saturating_add(barrier.append_byte_count()),
            access: PhysicalEffectAccess::Write,
        }];
    }
    if let Some(checkpoint) = scope.checkpoint_target() {
        return vec![lower_checkpoint(checkpoint.action())];
    }
    if let Some(reclamation) = scope.wal_reclamation_target() {
        let segment = reclamation.segment();
        return vec![PhysicalEffectKey::DeleteWal {
            segment: segment.segment().get(),
            generation: segment.generation().get(),
        }];
    }
    if let Some(root) = scope.root_publication_target() {
        return lower_root(root.action());
    }
    let mut keys = Vec::with_capacity(scope.coordinates().len());
    for coordinate in scope.coordinates() {
        keys.push(range_or_allocator(
            coordinate.artifact(),
            coordinate.offset(),
            coordinate
                .offset()
                .saturating_add(u64::from(coordinate.length())),
            access,
        ));
    }
    assert!(
        !keys.is_empty(),
        "every physical work scope lowers to a coordination key"
    );
    keys
}

fn lower_inspection(
    range: worth_store_physical_format::PhysicalArtifactReadRange,
) -> PhysicalEffectKey {
    let end = range.offset().saturating_add(u64::from(range.length()));
    match range.target() {
        PhysicalArtifactReadTarget::Record(artifact) => {
            range_or_allocator(artifact, range.offset(), end, PhysicalEffectAccess::Read)
        }
        PhysicalArtifactReadTarget::Wal(segment) => PhysicalEffectKey::Wal {
            segment: segment.segment().get(),
            generation: segment.generation().get(),
            start: range.offset(),
            end,
            access: PhysicalEffectAccess::Read,
        },
        PhysicalArtifactReadTarget::Checkpoint(_) => PhysicalEffectKey::Checkpoint {
            start: range.offset(),
            end,
            whole: false,
            access: PhysicalEffectAccess::Read,
        },
        PhysicalArtifactReadTarget::PhysicalWork(identity) => PhysicalEffectKey::Obligation {
            identity,
            access: PhysicalEffectAccess::Read,
        },
    }
}

fn lower_named_artifact(
    artifact: RecordArtifactFile,
    access: PhysicalEffectAccess,
) -> PhysicalEffectKey {
    match allocator_key(artifact) {
        Some(key) => key,
        None => PhysicalEffectKey::WholeArtifact { artifact, access },
    }
}

fn lower_checkpoint(action: PhysicalCheckpointWorkAction) -> PhysicalEffectKey {
    match action {
        PhysicalCheckpointWorkAction::SynchronizeNamespace => PhysicalEffectKey::Namespace,
        PhysicalCheckpointWorkAction::CreateCandidate { byte_count } => {
            PhysicalEffectKey::Checkpoint {
                start: 0,
                end: byte_count,
                whole: false,
                access: PhysicalEffectAccess::Write,
            }
        }
        PhysicalCheckpointWorkAction::AppendCandidate { offset, byte_count } => {
            PhysicalEffectKey::Checkpoint {
                start: offset,
                end: offset.saturating_add(byte_count),
                whole: false,
                access: PhysicalEffectAccess::Write,
            }
        }
        PhysicalCheckpointWorkAction::SynchronizeCandidate
        | PhysicalCheckpointWorkAction::RemoveCandidate
        | PhysicalCheckpointWorkAction::PublishCandidate => PhysicalEffectKey::Checkpoint {
            start: 0,
            end: u64::MAX,
            whole: true,
            access: PhysicalEffectAccess::Write,
        },
    }
}

fn lower_root(action: PhysicalRootPublicationWorkAction) -> Vec<PhysicalEffectKey> {
    match action {
        PhysicalRootPublicationWorkAction::SynchronizeParentNamespace => {
            vec![
                PhysicalEffectKey::Namespace,
                PhysicalEffectKey::RootPublication {
                    access: PhysicalEffectAccess::Write,
                },
            ]
        }
        PhysicalRootPublicationWorkAction::ReplaceBootstrapCatalog => vec![
            PhysicalEffectKey::WholeArtifact {
                artifact: RecordArtifactFile::BootstrapCatalog,
                access: PhysicalEffectAccess::Write,
            },
            PhysicalEffectKey::RootPublication {
                access: PhysicalEffectAccess::Write,
            },
        ],
        // The candidate's bytes were written by earlier range writes; the
        // barrier only makes them durable. A shared artifact such as an
        // extent arena keeps serving committed ranges to cold readers while
        // it synchronizes, so the barrier must not exclude them, and the
        // barriers of one publication's distinct artifacts overlap.
        PhysicalRootPublicationWorkAction::SynchronizeCandidateArtifact { artifact } => vec![
            PhysicalEffectKey::WholeArtifact {
                artifact,
                access: PhysicalEffectAccess::Synchronize,
            },
            PhysicalEffectKey::RootPublication {
                access: PhysicalEffectAccess::Synchronize,
            },
        ],
    }
}

fn range_or_allocator(
    artifact: RecordArtifactFile,
    start: u64,
    end: u64,
    access: PhysicalEffectAccess,
) -> PhysicalEffectKey {
    match allocator_key(artifact) {
        Some(key) => key,
        None => PhysicalEffectKey::Range {
            artifact,
            start,
            end,
            access,
        },
    }
}

fn allocator_key(artifact: RecordArtifactFile) -> Option<PhysicalEffectKey> {
    match artifact {
        RecordArtifactFile::FreeSpaceManifest { generation } => {
            Some(PhysicalEffectKey::Allocator {
                generation,
                block: None,
            })
        }
        RecordArtifactFile::FreeSpaceMembershipBlock { generation, block } => {
            Some(PhysicalEffectKey::Allocator {
                generation,
                block: Some(block),
            })
        }
        _ => None,
    }
}

const fn access_for(operation: PhysicalWorkOperationFamily) -> PhysicalEffectAccess {
    match operation {
        PhysicalWorkOperationFamily::ArtifactMetadataRead
        | PhysicalWorkOperationFamily::ArtifactRangeRead => PhysicalEffectAccess::Read,
        PhysicalWorkOperationFamily::ArtifactRangeWrite
        | PhysicalWorkOperationFamily::ArtifactPublication
        | PhysicalWorkOperationFamily::CheckpointCapture
        | PhysicalWorkOperationFamily::WalAppend
        | PhysicalWorkOperationFamily::DurabilityBarrier
        | PhysicalWorkOperationFamily::WalReclamation
        | PhysicalWorkOperationFamily::RootPublication => PhysicalEffectAccess::Write,
    }
}

#[cfg(test)]
mod tests {
    use worth_store_physical_format::{RecordArtifactFile, RecordFrameCoordinate};

    use super::lower_scope;
    use crate::physical_runtime::work::effect_footprint::{
        PhysicalEffectAccess, PhysicalEffectKey,
    };
    use crate::physical_runtime::work::PhysicalWorkScope;

    const SEGMENT: RecordArtifactFile = RecordArtifactFile::Segment {
        segment: 4,
        generation: 1,
    };

    #[test]
    fn scope_lowering_never_emits_an_empty_key_list() {
        let artifact = PhysicalWorkScope::artifact(SEGMENT);
        let one = PhysicalWorkScope::one(RecordFrameCoordinate::new(SEGMENT, 0, 16).unwrap());
        assert!(matches!(
            lower_scope(&artifact, PhysicalEffectAccess::Write)[..],
            [PhysicalEffectKey::WholeArtifact { .. }]
        ));
        let removal = PhysicalWorkScope::artifact_removal(SEGMENT);
        assert!(matches!(
            lower_scope(&removal, PhysicalEffectAccess::Write)[..],
            [PhysicalEffectKey::DeleteArtifact { .. }]
        ));
        assert!(matches!(
            lower_scope(&one, PhysicalEffectAccess::Read)[..],
            [PhysicalEffectKey::Range { .. }]
        ));
        let free =
            PhysicalWorkScope::artifact(RecordArtifactFile::FreeSpaceManifest { generation: 3 });
        assert!(matches!(
            lower_scope(&free, PhysicalEffectAccess::Write)[..],
            [PhysicalEffectKey::Allocator {
                generation: 3,
                block: None
            }]
        ));
    }
}
