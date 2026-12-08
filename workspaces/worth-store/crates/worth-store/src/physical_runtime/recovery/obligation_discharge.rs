//! Settlement of integrity-admitted work left by one prior runtime.

use std::collections::BTreeSet;

use sha2::{Digest, Sha256};
use worth_store_physical_backend::{ArtifactTreeFile, QualifiedFilesystemMedia};
use worth_store_physical_format::{
    PhysicalPageSizeClass, RecordArtifactFile, RecordFrameCoordinate,
};

use crate::physical_runtime::{
    record_serving::residency::artifact_tree::{
        layout::RecordArtifactDirectories, PhysicalRecordArtifactTree,
    },
    work::PhysicalEffectRecoveryInventory,
    PhysicalWorkOperationFamily, PhysicalWorkRecoveryLocator, PhysicalWorkRecoveryTarget,
};

use super::{
    checkpoint_obligation::{self, CheckpointSettlement},
    RecoveryCheckpointReason, RecoveryFailureKind, RecoveryReportEnvelope, RecoveryWorkReason,
};

#[derive(Default)]
pub(in crate::physical_runtime) struct RecoveryObligationPlan {
    obligations: Vec<PlannedObligation>,
    selected_checkpoint: u64,
}

struct PlannedObligation {
    locator: PhysicalWorkRecoveryLocator,
    marker: ArtifactTreeFile,
    settlement: Settlement,
}

#[derive(Clone, Copy)]
enum Settlement {
    WalReplay,
    Checkpoint(CheckpointSettlement),
    RecordNamespace,
    CatalogReplacement,
    Range(RecordFrameCoordinate),
    ArtifactSync(RecordArtifactFile),
    ProvenArenaRemoval,
}

impl RecoveryObligationPlan {
    pub(in crate::physical_runtime) fn admit(
        journal: &PhysicalEffectRecoveryInventory,
        selected_checkpoint: u64,
        arena_removal: Option<u64>,
    ) -> Result<Self, RecoveryWorkReason> {
        if journal.evidence_damaged() {
            return Err(RecoveryWorkReason::DamagedJournal);
        }
        let mut incarnation = None;
        let mut obligations = Vec::new();
        for (locator, marker) in journal.markers() {
            let source = (locator.runtime(), locator.generation());
            if *incarnation.get_or_insert(source) != source {
                return Err(unresolved(locator));
            }
            let settlement = Settlement::adjudicate(locator, selected_checkpoint, arena_removal)
                .ok_or_else(|| unresolved(locator))?;
            obligations.push(PlannedObligation {
                locator,
                marker,
                settlement,
            });
        }
        if obligations.len() != journal.obligations().len() {
            return Err(RecoveryWorkReason::DamagedJournal);
        }
        Ok(Self {
            obligations,
            selected_checkpoint,
        })
    }

    pub(super) fn observes_replayed_arenas(&self) -> bool {
        self.obligations.iter().any(|obligation| {
            let artifact = match obligation.settlement {
                Settlement::Range(range) => range.artifact(),
                Settlement::ArtifactSync(artifact) => artifact,
                _ => return false,
            };
            matches!(artifact, RecordArtifactFile::ExtentArena { .. })
        })
    }

    pub(super) fn settle(
        self,
        media: &QualifiedFilesystemMedia,
        report: &mut RecoveryReportEnvelope,
        published: bool,
        arena_writes: &[RecordFrameCoordinate],
        discarded: impl Fn(RecordArtifactFile) -> bool,
    ) -> Result<Vec<ArtifactTreeFile>, RecoveryFailureKind> {
        let rewritten_arenas = arena_writes.iter().map(|range| range.artifact()).collect();
        let verified_arenas = self.require_artifacts_settled(
            media,
            report.recovered_generation,
            arena_writes,
            &rewritten_arenas,
            &discarded,
        )?;
        self.synchronize_settlement(
            media,
            published,
            &rewritten_arenas,
            verified_arenas,
            &mut report.discarded_orphan_files,
        )?;
        Ok(self
            .obligations
            .into_iter()
            .map(|obligation| obligation.marker)
            .collect())
    }

    fn require_artifacts_settled(
        &self,
        media: &QualifiedFilesystemMedia,
        generation: u64,
        arena_writes: &[RecordFrameCoordinate],
        rewritten_arenas: &BTreeSet<RecordArtifactFile>,
        discarded: &impl Fn(RecordArtifactFile) -> bool,
    ) -> Result<BTreeSet<RecordArtifactFile>, RecoveryFailureKind> {
        let failure = |locator| RecoveryFailureKind::CorruptCheckpointOrManifest {
            generation,
            reason: RecoveryCheckpointReason::Work(unresolved(locator)),
        };
        let rewritten_ranges: BTreeSet<_> = arena_writes.iter().copied().collect();
        let mut verified_arenas = BTreeSet::new();
        for obligation in &self.obligations {
            if let Settlement::Range(range) = obligation.settlement
                && !discarded(range.artifact())
                && !rewritten_ranges.contains(&range)
            {
                if !matches_recorded_arena_write(media, range, obligation.locator.payload_digest())?
                {
                    return Err(failure(obligation.locator));
                }
                verified_arenas.insert(range.artifact());
            }
        }
        for obligation in &self.obligations {
            if let Settlement::ArtifactSync(artifact) = obligation.settlement
                && !discarded(artifact)
                && !rewritten_arenas.contains(&artifact)
                && !verified_arenas.contains(&artifact)
                && !root_protocol_slot(artifact)
            {
                return Err(failure(obligation.locator));
            }
        }
        Ok(verified_arenas)
    }

    fn synchronize_settlement(
        &self,
        media: &QualifiedFilesystemMedia,
        published: bool,
        rewritten_arenas: &BTreeSet<RecordArtifactFile>,
        verified_arenas: BTreeSet<RecordArtifactFile>,
        removed: &mut u64,
    ) -> Result<(), RecoveryFailureKind> {
        let artifacts = PhysicalRecordArtifactTree::new(media);
        let tree = media.artifact_tree();
        let mut synchronize_record_family = false;
        let mut root_slots = BTreeSet::new();
        let mut settle_unselected_checkpoint = false;
        let mut synchronize_selected_checkpoint = false;
        let mut synchronize_arenas = !verified_arenas.is_empty();
        for obligation in &self.obligations {
            match obligation.settlement {
                Settlement::Checkpoint(CheckpointSettlement::DiscardUnselectedCandidate) => {
                    settle_unselected_checkpoint = true;
                }
                Settlement::Checkpoint(CheckpointSettlement::SynchronizeSelectedPublication) => {
                    synchronize_selected_checkpoint = true;
                }
                Settlement::RecordNamespace => synchronize_record_family = true,
                Settlement::CatalogReplacement => {
                    root_slots.insert(RecordArtifactFile::BootstrapCatalog);
                }
                Settlement::ArtifactSync(artifact) if root_protocol_slot(artifact) => {
                    root_slots.insert(artifact);
                }
                Settlement::ArtifactSync(artifact)
                    if rewritten_arenas.contains(&artifact)
                        && matches!(
                            obligation.locator.target(),
                            PhysicalWorkRecoveryTarget::ArtifactParentSynchronization(_)
                        ) =>
                {
                    synchronize_arenas = true;
                }
                Settlement::WalReplay
                | Settlement::Range(_)
                | Settlement::ArtifactSync(_)
                | Settlement::ProvenArenaRemoval => {}
            }
        }
        checkpoint_obligation::discard_unselected_candidate(
            media,
            self.selected_checkpoint,
            settle_unselected_checkpoint,
            removed,
        )?;
        if synchronize_selected_checkpoint {
            checkpoint_obligation::synchronize_selected_publication(media)?;
        }
        for artifact in root_slots {
            if !published || artifact != RecordArtifactFile::BootstrapCatalog {
                tree.synchronize_file(&artifacts.artifact(artifact))
                    .map_err(|error| {
                        RecoveryFailureKind::media("synchronize recovered root protocol", error)
                    })?;
                synchronize_record_family = true;
            }
        }
        for artifact in verified_arenas {
            tree.synchronize_file(&artifacts.artifact(artifact))
                .map_err(|error| RecoveryFailureKind::media("synchronize verified arena", error))?;
        }
        if synchronize_arenas {
            tree.synchronize_directory(&RecordArtifactDirectories::shared().arenas)
                .map_err(|error| {
                    RecoveryFailureKind::media("synchronize rewritten artifact parent", error)
                })?;
        }
        if synchronize_record_family {
            tree.synchronize_directory(&RecordArtifactDirectories::shared().record_family)
                .map_err(|error| {
                    RecoveryFailureKind::media("synchronize recovered catalog namespace", error)
                })?;
        }
        Ok(())
    }
}

/// The retained record binds the intended bytes at this exact coordinate.
/// A successful read establishes a completed write even if its response was
/// indeterminate. A fresh file and parent barrier make that evidence durable.
fn matches_recorded_arena_write(
    media: &QualifiedFilesystemMedia,
    range: RecordFrameCoordinate,
    expected: Option<[u8; 32]>,
) -> Result<bool, RecoveryFailureKind> {
    let Some(expected) = expected else {
        return Ok(false);
    };
    if !matches!(range.artifact(), RecordArtifactFile::ExtentArena { .. })
        || range.length() > PhysicalPageSizeClass::KiB64.bytes()
    {
        return Ok(false);
    }
    let tree = media.artifact_tree();
    let artifact = PhysicalRecordArtifactTree::new(media).artifact(range.artifact());
    let failure = |error| RecoveryFailureKind::media("verify recovered arena range", error);
    let end = range.offset() + u64::from(range.length());
    if tree.file_length(&artifact).map_err(failure)? < end {
        return Ok(false);
    }
    let mut bytes = [0; 8192];
    let mut digest = Sha256::new();
    let mut offset = range.offset();
    while offset < end {
        let length = (end - offset).min(bytes.len() as u64) as usize;
        let chunk = &mut bytes[..length];
        tree.read_exact_at(&artifact, offset, chunk)
            .map_err(failure)?;
        digest.update(chunk);
        offset += length as u64;
    }
    Ok(<[u8; 32]>::from(digest.finalize()) == expected)
}

impl Settlement {
    fn adjudicate(
        locator: PhysicalWorkRecoveryLocator,
        selected_checkpoint: u64,
        arena_removal: Option<u64>,
    ) -> Option<Self> {
        use PhysicalWorkRecoveryTarget as Target;
        match locator.target() {
            Target::WalArtifactInterval { .. } => Some(Self::WalReplay),
            Target::Checkpoint { sequence, action } => {
                CheckpointSettlement::adjudicate(selected_checkpoint, sequence, action)
                    .map(Self::Checkpoint)
            }
            Target::RecordNamespaceSynchronization => Some(Self::RecordNamespace),
            Target::CatalogReplacement(RecordArtifactFile::CatalogCandidate { .. }) => {
                Some(Self::CatalogReplacement)
            }
            Target::Range(coordinate) => Some(Self::Range(coordinate)),
            Target::ArtifactFileSynchronization(artifact)
            | Target::ArtifactParentSynchronization(artifact) => Some(Self::ArtifactSync(artifact)),
            Target::ArtifactRemoval(RecordArtifactFile::ExtentArena { arena })
                if locator.family() == PhysicalWorkOperationFamily::RootPublication
                    && arena_removal == Some(arena) =>
            {
                Some(Self::ProvenArenaRemoval)
            }
            Target::ArtifactRemoval(_)
            | Target::WalSegmentReclamation { .. }
            | Target::CatalogReplacement(_) => None,
        }
    }
}

/// The atomic root protocol slots were adjudicated by catalog/selector admission.
/// A fresh file and namespace barrier settles any retained synchronization.
fn root_protocol_slot(artifact: RecordArtifactFile) -> bool {
    matches!(
        artifact,
        RecordArtifactFile::BootstrapCatalog
            | RecordArtifactFile::CurrentRootSelector
            | RecordArtifactFile::PreviousRootSelector
    )
}

fn unresolved(locator: PhysicalWorkRecoveryLocator) -> RecoveryWorkReason {
    RecoveryWorkReason::UnresolvedObligation {
        family: locator.family(),
        target: locator.target(),
    }
}
