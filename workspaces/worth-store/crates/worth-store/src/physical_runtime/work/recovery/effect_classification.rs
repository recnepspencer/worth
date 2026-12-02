use super::{
    super::PhysicalWorkOperationFamily, PhysicalCheckpointRecoveryAction,
    PhysicalWorkRecoveryTarget,
};

/// When an effect's recovery record becomes durable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PhysicalEffectJournaling {
    /// The record is durable before the effect starts.
    BeforeEffect,
    /// A pure flush is idempotent and publishes nothing until it completes, so
    /// a crash during it leaves the same media state as a crash just before
    /// it. Its record is written only if its outcome is retained.
    OnlyIfRetained,
}

/// Whether an effect writes bytes that some durable root may read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum PhysicalEffectExposure {
    /// The effect may change media a durable root reads, or its completion
    /// makes it durable: its family and target decide its journaling.
    Target,
    /// A buffered write no durable root reads: the creation of a new
    /// artifact, or the writeback of a root candidate's frame. Its record
    /// would retire when the write completes, before any flush, so a crash
    /// during the write leaves the same media as a crash just after it: some
    /// of the bytes, in a place nothing reads. Recovery already handles that
    /// state without a record, so the record is written only if the outcome
    /// is retained. A root collapse writes dozens of such frames; each used
    /// to journal, flush and durably retire its own record.
    UnreachedBufferedWrite,
}

/// Every operation family and target is classified explicitly: a new variant
/// does not compile until its journaling is decided.
pub(super) const fn journaling(
    operation: PhysicalWorkOperationFamily,
    target: PhysicalWorkRecoveryTarget,
    exposure: PhysicalEffectExposure,
) -> PhysicalEffectJournaling {
    if let PhysicalEffectExposure::UnreachedBufferedWrite = exposure {
        return PhysicalEffectJournaling::OnlyIfRetained;
    }
    match operation {
        PhysicalWorkOperationFamily::DurabilityBarrier => PhysicalEffectJournaling::OnlyIfRetained,
        PhysicalWorkOperationFamily::ArtifactMetadataRead
        | PhysicalWorkOperationFamily::ArtifactRangeRead
        | PhysicalWorkOperationFamily::ArtifactRangeWrite
        | PhysicalWorkOperationFamily::ArtifactPublication
        | PhysicalWorkOperationFamily::CheckpointCapture
        | PhysicalWorkOperationFamily::WalAppend
        | PhysicalWorkOperationFamily::WalReclamation
        | PhysicalWorkOperationFamily::RootPublication => target_journaling(target),
    }
}

const fn target_journaling(target: PhysicalWorkRecoveryTarget) -> PhysicalEffectJournaling {
    match target {
        // A WAL interval is self-describing: reopen verifies every frame,
        // truncates an interrupted active tail and removes an interrupted
        // segment start without consulting any record, and recovery settles
        // a WAL-interval record unconditionally. A crash during the append
        // therefore leaves the same recoverable WAL as a crash just before it.
        PhysicalWorkRecoveryTarget::WalArtifactInterval { .. }
        | PhysicalWorkRecoveryTarget::ArtifactFileSynchronization(_)
        | PhysicalWorkRecoveryTarget::ArtifactParentSynchronization(_)
        | PhysicalWorkRecoveryTarget::RecordNamespaceSynchronization => {
            PhysicalEffectJournaling::OnlyIfRetained
        }
        PhysicalWorkRecoveryTarget::Checkpoint { action, .. } => checkpoint_journaling(action),
        PhysicalWorkRecoveryTarget::Range(_)
        | PhysicalWorkRecoveryTarget::WalSegmentReclamation { .. }
        | PhysicalWorkRecoveryTarget::CatalogReplacement(_)
        | PhysicalWorkRecoveryTarget::ArtifactRemoval(_) => PhysicalEffectJournaling::BeforeEffect,
    }
}

const fn checkpoint_journaling(
    action: PhysicalCheckpointRecoveryAction,
) -> PhysicalEffectJournaling {
    match action {
        PhysicalCheckpointRecoveryAction::SynchronizeCandidate
        | PhysicalCheckpointRecoveryAction::SynchronizeNamespace => {
            PhysicalEffectJournaling::OnlyIfRetained
        }
        PhysicalCheckpointRecoveryAction::CreateCandidate { .. }
        | PhysicalCheckpointRecoveryAction::AppendCandidate { .. }
        | PhysicalCheckpointRecoveryAction::RemoveCandidate
        | PhysicalCheckpointRecoveryAction::PublishCandidate => {
            PhysicalEffectJournaling::BeforeEffect
        }
    }
}
