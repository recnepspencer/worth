//! Staged checkpoint publication, for members too large to hold at once.
//!
//! A producer can stage permanent members and isolated managed-index chunks
//! through one Store staging session. Capture groups small permanent members
//! into bounded batches. The section's
//! member transport then adopts staged members, carries members the previous
//! checkpoint already holds, and writes the remaining members; finalizing
//! advances the checkpoint anchor once, atomically, with every member.
//! Aborting, dropping or a reopen before finalization leaves the previous
//! checkpoint untouched and its staged chunks released by the Store.
use sha2::{Digest, Sha256};
use worth_execution::{ExecutionImmutableBytes, ExecutionInterruptionView};
use worth_relational::facade::durability::RelationalDurableMemberLocator as Key;
use worth_store::physical_runtime::{
    AdmittedRecordPlacementPolicy, AnchoredRecordMember, AnchoredRecordName,
    AnchoredRecordPublication, AnchoredRecordPublicationFailure, AnchoredRecordPublicationStart,
    AnchoredRecordPublished, AnchoredRecordStagedMember, AnchoredRecordStagingReclamation,
    AnchoredRecordStagingSession, AnchoredRecords, PhysicalMutationDeadline,
};

use super::members::StagedChunks;

#[derive(Clone, Copy)]
enum MemberPlacement {
    Permanent,
    Isolated,
}

enum StageInput {
    Existing(AnchoredRecordStagedMember),
    New(AnchoredRecordMember),
}

#[derive(Default)]
pub(super) struct StagedCheckpointMember {
    permanent: Option<AnchoredRecordStagedMember>,
    isolated: Option<AnchoredRecordStagedMember>,
}

impl StagedCheckpointMember {
    /// As in an ordinary publication, isolation wins when two placements
    /// name the same content in the transport.
    pub(super) fn transport(&self) -> Option<&AnchoredRecordStagedMember> {
        self.isolated.as_ref().or(self.permanent.as_ref())
    }
}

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
        self.stage_with_placement(
            records,
            locator,
            bytes,
            interruption,
            MemberPlacement::Isolated,
        )
        .map(drop)
    }

    /// Makes one permanent member durable and returns its adoption handle.
    /// The Store stages the bytes under ordinary permanent placement and
    /// holds only the locator after this call. The producer can release its
    /// own byte custody before encoding the next member.
    pub fn stage_member(
        &mut self,
        records: &AnchoredRecords<'_>,
        locator: Key,
        bytes: ExecutionImmutableBytes,
        interruption: Option<ExecutionInterruptionView>,
    ) -> Result<AnchoredRecordStagedMember, RelationalCheckpointStagingDenial> {
        self.stage_with_placement(
            records,
            locator,
            bytes,
            interruption,
            MemberPlacement::Permanent,
        )
    }

    fn stage_with_placement(
        &mut self,
        records: &AnchoredRecords<'_>,
        locator: Key,
        bytes: ExecutionImmutableBytes,
        interruption: Option<ExecutionInterruptionView>,
        placement: MemberPlacement,
    ) -> Result<AnchoredRecordStagedMember, RelationalCheckpointStagingDenial> {
        self.session
            .verify_open(records)
            .map_err(RelationalCheckpointStagingDenial::Store)?;
        let chunk = match self.prepare_member(locator, bytes, placement)? {
            StageInput::Existing(member) => return Ok(member),
            StageInput::New(chunk) => chunk,
        };
        let member = self
            .session
            .stage(records, chunk, interruption)
            .map_err(RelationalCheckpointStagingDenial::Store)?;
        self.remember(locator, placement, member.clone());
        Ok(member)
    }

    fn prepare_member(
        &self,
        locator: Key,
        bytes: ExecutionImmutableBytes,
        placement: MemberPlacement,
    ) -> Result<StageInput, RelationalCheckpointStagingDenial> {
        if bytes.len() as u64 != locator.length {
            return Err(RelationalCheckpointStagingDenial::LengthMismatch);
        }
        let existing = self
            .staged
            .get(&locator)
            .and_then(|staged| match placement {
                MemberPlacement::Permanent => staged.permanent.as_ref(),
                MemberPlacement::Isolated => staged.isolated.as_ref(),
            });
        if let Some(staged) = existing {
            verify_key(locator, &bytes)?;
            return Ok(StageInput::Existing(staged.clone()));
        }
        let key = locator.sha256;
        let chunk = match placement {
            MemberPlacement::Permanent => AnchoredRecordMember::Shared { key, bytes },
            MemberPlacement::Isolated => AnchoredRecordMember::SharedIsolated { key, bytes },
        };
        Ok(StageInput::New(chunk))
    }

    fn remember(
        &mut self,
        locator: Key,
        placement: MemberPlacement,
        member: AnchoredRecordStagedMember,
    ) {
        let entry = self.staged.entry(locator).or_default();
        match placement {
            MemberPlacement::Permanent => entry.permanent = Some(member),
            MemberPlacement::Isolated => entry.isolated = Some(member),
        }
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

fn verify_key(
    locator: Key,
    bytes: &ExecutionImmutableBytes,
) -> Result<(), RelationalCheckpointStagingDenial> {
    if <[u8; 32]>::from(Sha256::digest(bytes.bytes())) == locator.sha256 {
        Ok(())
    } else {
        Err(RelationalCheckpointStagingDenial::Store(
            AnchoredRecordPublicationFailure::MemberKeyMismatch { index: 0 },
        ))
    }
}

mod capture_sink;

#[cfg(test)]
mod tests;
