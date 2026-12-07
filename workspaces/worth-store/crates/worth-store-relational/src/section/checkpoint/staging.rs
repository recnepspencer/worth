//! Staged checkpoint publication, for members too large to hold at once.
//!
//! A chunked capture stages each isolated chunk (a managed-index chunk, for
//! example) through one Store staging session as soon as it is serialized,
//! and drops it: the Store has made the chunk durable and ledgered it before
//! `stage_isolated_chunk` returns, so peak memory is one chunk. The section's
//! member transport then adopts staged chunks, carries chunks the previous
//! checkpoint already holds, and writes the remaining members; finalizing
//! advances the checkpoint anchor once, atomically, with every member.
//! Aborting, dropping or a reopen before finalization leaves the previous
//! checkpoint untouched and its staged chunks released by the Store.
use worth_execution::{ExecutionImmutableBytes, ExecutionInterruptionView};
use worth_relational::facade::durability::RelationalDurableMemberLocator as Key;
use worth_store::physical_runtime::{
    AdmittedRecordPlacementPolicy, AnchoredRecordMember, AnchoredRecordName,
    AnchoredRecordPublication, AnchoredRecordPublicationFailure, AnchoredRecordPublicationStart,
    AnchoredRecordPublished, AnchoredRecordStagingReclamation, AnchoredRecordStagingSession,
    AnchoredRecords, PhysicalMutationDeadline,
};

use super::members::StagedChunks;

/// One checkpoint's staging session and the chunks it made durable.
/// Not `Clone`: one capture owns the session until it finalizes or aborts.
#[must_use]
pub struct RelationalCheckpointStaging {
    session: AnchoredRecordStagingSession,
    staged: StagedChunks,
}

/// Why one chunk was not staged.
#[derive(Debug)]
pub enum RelationalCheckpointStagingDenial {
    /// The chunk is not as long as its locator says. No effect.
    LengthMismatch,
    /// The Store refused the chunk or its staging step failed: a key that
    /// does not hash the bytes, an oversized chunk, a busy door, a foreign or
    /// superseded session.
    Store(AnchoredRecordPublicationFailure),
}

impl RelationalCheckpointStaging {
    /// Opens staging for the checkpoint `anchor` replacing `expected_generation`.
    /// Releases what an abandoned earlier session left before staging begins.
    pub fn begin(
        records: &AnchoredRecords<'_>,
        anchor: AnchoredRecordName,
        expected_generation: u64,
        placement: AdmittedRecordPlacementPolicy,
        deadline: PhysicalMutationDeadline,
    ) -> Result<Self, AnchoredRecordPublicationFailure> {
        Ok(Self {
            session: records.begin_staging(anchor, expected_generation, placement, deadline)?,
            staged: StagedChunks::new(),
        })
    }

    /// Makes one isolated chunk durable under the Store's key and size checks.
    ///
    /// The bytes move into the Store and are dropped once durable; a funded
    /// handle bills nothing more here. When this returns, the caller may drop
    /// its own handles and reservation before serializing the next chunk. A
    /// chunk already staged under the same locator is not written twice.
    pub fn stage_isolated_chunk(
        &mut self,
        records: &AnchoredRecords<'_>,
        locator: Key,
        bytes: ExecutionImmutableBytes,
        interruption: Option<ExecutionInterruptionView>,
    ) -> Result<(), RelationalCheckpointStagingDenial> {
        if bytes.len() as u64 != locator.length {
            return Err(RelationalCheckpointStagingDenial::LengthMismatch);
        }
        self.session
            .verify_open(records)
            .map_err(RelationalCheckpointStagingDenial::Store)?;
        if self.staged.contains_key(&locator) {
            return Ok(());
        }
        let chunk = AnchoredRecordMember::SharedIsolated {
            key: locator.sha256,
            bytes,
        };
        let member = self
            .session
            .stage(records, chunk, interruption)
            .map_err(RelationalCheckpointStagingDenial::Store)?;
        self.staged.insert(locator, member);
        Ok(())
    }

    /// The checkpoint anchor generation this session will replace.
    pub fn expected_generation(&self) -> u64 {
        self.session.expected_generation()
    }

    /// The locators of the chunks this session staged, in locator order.
    pub fn staged_chunks(&self) -> impl ExactSizeIterator<Item = Key> + '_ {
        self.staged.keys().copied()
    }

    /// Publishes the checkpoint value: its members from the section's
    /// `prepare_staged_members`, and its payload. The single commit point.
    pub fn finalize(
        &mut self,
        records: &AnchoredRecords<'_>,
        publication: AnchoredRecordPublication,
    ) -> Result<AnchoredRecordPublished, AnchoredRecordPublicationFailure> {
        self.session.finalize(records, publication)
    }

    /// `finalize`, as a caller-driven publication observing `interruption`.
    pub fn start_finalize(
        &mut self,
        records: &AnchoredRecords<'_>,
        publication: AnchoredRecordPublication,
        interruption: ExecutionInterruptionView,
    ) -> AnchoredRecordPublicationStart {
        self.session
            .start_finalize(records, publication, interruption)
    }

    /// Releases every staged chunk; the previous checkpoint is untouched.
    pub fn abort(
        self,
        records: &AnchoredRecords<'_>,
    ) -> Result<AnchoredRecordStagingReclamation, AnchoredRecordPublicationFailure> {
        self.session.abort(records)
    }

    pub(super) fn chunks(&self) -> &StagedChunks {
        &self.staged
    }
}

mod capture_sink;

#[cfg(test)]
mod tests;
