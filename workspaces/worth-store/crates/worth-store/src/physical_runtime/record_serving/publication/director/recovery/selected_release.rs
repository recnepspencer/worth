use std::num::NonZeroU64;

use worth_store_physical_format::{
    DurablePhysicalRootManifest, RecordArtifactFile, ReleaseCustodyHeadBlockV1,
    ReleaseCustodyHeadEntryV1, ReleaseCustodyHeadRosterDigestV1,
};

use super::{staging_failure, RecordPublicationDirector};
use crate::physical_runtime::{
    record_serving::residency::record_frame_reader::RecordFrameReader,
    recovery::{release_checkpoint::ReleaseCheckpoint, replay_wal::RedoMember},
    RecoveryCheckpointReason, RecoveryFailureKind,
};

impl RecordPublicationDirector {
    pub(in crate::physical_runtime) fn restore_selected_release(
        &self,
        checkpoint: Option<&ReleaseCheckpoint>,
        history: &[RedoMember],
        roots: &[DurablePhysicalRootManifest],
    ) -> Result<(), RecoveryFailureKind> {
        let root = self.current_root();
        let corrupt = || RecoveryFailureKind::CorruptCheckpointOrManifest {
            generation: root.generation(),
            reason: RecoveryCheckpointReason::RecoveredHeadWitnessMismatch,
        };
        if let Some(checkpoint) = checkpoint {
            let entries =
                self.read_release_roster(&checkpoint.root, checkpoint.accumulator.head_count())?;
            self.root_owner
                .restore_release_checkpoint(checkpoint, entries)
                .map_err(|_| corrupt())?;
        }
        for member in history {
            let source = member.payload.source_root_generation();
            let successor = roots
                .iter()
                .find(|root| root.generation().checked_sub(1) == Some(source))
                .ok_or_else(corrupt)?;
            self.root_owner
                .restore_release_step(member, successor, self.format.declaration())
                .map_err(|denial| staging_failure::release(denial).report(member))?;
        }
        self.root_owner
            .verify_reopened_release_root()
            .map_err(|_| corrupt())?;
        if let Some((count, expected)) = self
            .root_owner
            .reopened_release_commitment()
            .map_err(|_| corrupt())?
        {
            // An already-verified checkpoint roster is also the selected
            // roster when no later release step changed its root.
            if checkpoint.is_some_and(|checkpoint| {
                checkpoint.root.release_custody_head_root() == root.release_custody_head_root()
            }) && history.is_empty()
            {
                return Ok(());
            }
            let mut digest =
                ReleaseCustodyHeadRosterDigestV1::new(root.release_custody_head_root(), count);
            for entry in self.read_release_roster(&root, count)? {
                digest.push(entry).map_err(|_| corrupt())?;
            }
            if digest.finish() != (count, expected) {
                return Err(corrupt());
            }
        }
        Ok(())
    }

    fn read_release_roster(
        &self,
        root: &DurablePhysicalRootManifest,
        count: u64,
    ) -> Result<Vec<ReleaseCustodyHeadEntryV1>, RecoveryFailureKind> {
        let corrupt = || RecoveryFailureKind::CorruptCheckpointOrManifest {
            generation: root.generation(),
            reason: RecoveryCheckpointReason::RecoveredHeadReadRejected,
        };
        if count == 0 && root.release_custody_head_root().is_none() {
            return Ok(Vec::new());
        }
        let page_bytes = self.format.declaration().page_size().bytes();
        let bytes = count
            .checked_mul(std::mem::size_of::<ReleaseCustodyHeadEntryV1>() as u64)
            .and_then(|bytes| bytes.checked_add(u64::from(page_bytes) * 3))
            .and_then(NonZeroU64::new)
            .ok_or_else(corrupt)?;
        let allocation = self
            .residency
            .begin_foreground_write_operation(bytes)
            .map_err(|failure| {
                crate::physical_runtime::recovery::refusal::residency(
                    failure.into(),
                    root.generation(),
                )
            })?;
        let reader = RecordFrameReader::serving(self.residency.clone());
        let mut entries = Vec::new();
        entries
            .try_reserve_exact(usize::try_from(count).map_err(|_| corrupt())?)
            .map_err(|_| corrupt())?;
        let mut pending = vec![root.release_custody_head_root().ok_or_else(corrupt)?];
        while let Some(reference) = pending.pop() {
            if reference.block() >= root.next_release_custody_head_block()
                || reference.generation() > root.generation()
            {
                return Err(corrupt());
            }
            let loaded = reader
                .load_bounded(
                    &allocation,
                    RecordArtifactFile::ReleaseCustodyHeadBlock {
                        generation: reference.generation(),
                        block: reference.block(),
                    },
                    page_bytes,
                )
                .map_err(|_| corrupt())?;
            let (block, format) = ReleaseCustodyHeadBlockV1::decode(
                &loaded.to_vec(),
                reference,
                root.tree_identity(),
            )
            .map_err(|_| corrupt())?;
            if format != self.format.declaration() {
                return Err(corrupt());
            }
            if let Some(leaf) = block.entries() {
                if entries.len() + leaf.len() > entries.capacity() {
                    return Err(corrupt());
                }
                entries.extend_from_slice(leaf);
            } else if let Some(children) = block.children() {
                pending.extend(children.iter().rev());
            }
        }
        if entries.len() as u64 != count {
            return Err(corrupt());
        }
        Ok(entries)
    }
}
