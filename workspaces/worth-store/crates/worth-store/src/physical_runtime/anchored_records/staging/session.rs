//! One staging session: opening it, staging bounded batches, and
//! aborting it. Finalizing lives in `finalize`.
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, Weak};

use worth_proof::{LinearResource, TerminalState};

use super::super::{
    AnchoredRecordMember, AnchoredRecordName, AnchoredRecordPublication,
    AnchoredRecordPublicationFailure, AnchoredRecordState, AnchoredRecords,
};
use super::ledger::{
    ledger_name, session_descriptor, MAXIMUM_STAGED_CHUNKS, MAXIMUM_STAGE_BATCH_MEMBERS,
};
use super::member::{AnchoredRecordStagedMember, StagingToken};
use super::reclamation::AnchoredRecordStagingReclamation;
use super::role::StagingRole;
use super::AnchoredRecordStagingRefusal as Refusal;
use crate::physical_runtime::{
    AdmittedRecordPlacementPolicy, PhysicalMutationDeadline, RecordAppendDenial, RuntimeIdentity,
};

type Failure = AnchoredRecordPublicationFailure;

worth_proof::authority_marker!(AnchoredStagingCustodyAuthority);
pub(super) enum StagingDisposition {
    Finalized,
    Aborted,
    Abandoned,
}
impl TerminalState for StagingDisposition {
    fn label(&self) -> &'static str {
        match self {
            Self::Finalized => "finalized",
            Self::Aborted => "aborted",
            Self::Abandoned => "abandoned",
        }
    }
}
type StagingResource =
    LinearResource<StagingToken, StagingDisposition, AnchoredStagingCustodyAuthority>;

/// Marks this runtime's single staging session open; clears it when dropped.
pub(in crate::physical_runtime::anchored_records) struct OpenStaging {
    owner: Weak<Mutex<AnchoredRecordState>>,
}
impl OpenStaging {
    /// Opens the runtime's staging slot, returning the session's ordinal.
    pub(super) fn open(
        owner: &Arc<Mutex<AnchoredRecordState>>,
        names: &[AnchoredRecordName],
    ) -> Result<(Self, u64), Failure> {
        let mut state = owner.lock().unwrap_or_else(|p| p.into_inner());
        if names
            .iter()
            .any(|name| state.unresolved.contains(&name.anchor()))
        {
            return Err(Failure::Unresolved);
        }
        if state.staging_open {
            return Err(Failure::Staging(Refusal::SessionOpen));
        }
        state.staging_open = true;
        state.staging_sessions += 1;
        let opened = Self {
            owner: Arc::downgrade(owner),
        };
        Ok((opened, state.staging_sessions))
    }
}
impl Drop for OpenStaging {
    fn drop(&mut self) {
        if let Some(owner) = self.owner.upgrade() {
            owner.lock().unwrap_or_else(|p| p.into_inner()).staging_open = false;
        }
    }
}

/// A staging session for one anchored value. Not `Clone`: one owner stages,
/// finalizes or aborts. A runtime holds one open session at a time; a
/// finalized session frees it. Dropping an unfinished session leaves its
/// ledgered chunks for the next session or `reclaim_abandoned_staging` to
/// release.
#[must_use]
pub struct AnchoredRecordStagingSession {
    pub(super) runtime: RuntimeIdentity,
    pub(super) owner: Weak<Mutex<AnchoredRecordState>>,
    pub(super) target: AnchoredRecordName,
    pub(super) expected_generation: u64,
    descriptor: Vec<u8>,
    pub(super) token: StagingToken,
    pub(super) placement: AdmittedRecordPlacementPolicy,
    pub(super) deadline: PhysicalMutationDeadline,
    /// The ledger generation this session last observed or wrote.
    pub(super) ledger_generation: u64,
    pub(super) staged: usize,
    custody: Option<StagingResource>,
    /// Held until the session ends: finalized, aborted or dropped.
    pub(super) open: Option<OpenStaging>,
}

impl AnchoredRecords<'_> {
    /// Opens a staging session to replace `target` at `expected_generation`.
    ///
    /// Releases any records an abandoned session left in the ledger before
    /// the session stages anything; that release is this call's only effect.
    /// Refuses another open session, a stale generation, a reserved name and
    /// an unresolved target or ledger before any effect.
    pub fn begin_staging(
        &self,
        target: AnchoredRecordName,
        expected_generation: u64,
        placement: AdmittedRecordPlacementPolicy,
        deadline: PhysicalMutationDeadline,
    ) -> Result<AnchoredRecordStagingSession, Failure> {
        let ledger = ledger_name();
        let registry = self.runtime.journal_registry();
        if target == ledger || registry.reserves(ledger.anchor()) {
            return Err(Failure::Staging(Refusal::ReservedLedger));
        }
        if registry.reserves(target.anchor()) {
            return Err(Failure::ReservedForOrderedJournal);
        }
        let owner = self.runtime.anchored_publication_owner();
        let (open, ordinal) = OpenStaging::open(&owner, &[target, ledger])?;
        let reader = self.reader().map_err(Failure::Read)?;
        let current = self
            .current_anchor(&reader, target)
            .map_or(0, |anchor| anchor.generation());
        drop(reader);
        if current != expected_generation {
            return Err(Failure::GenerationConflict { current });
        }
        let (_, ledger_generation) = self.empty_ledger(None, placement, deadline)?;
        let runtime = self.runtime.runtime_identity();
        let (descriptor, token) = session_descriptor(runtime, ordinal, target, expected_generation);
        Ok(AnchoredRecordStagingSession {
            runtime,
            owner: Arc::downgrade(&owner),
            target,
            expected_generation,
            descriptor,
            token,
            placement,
            deadline,
            ledger_generation,
            staged: 0,
            custody: Some(LinearResource::mint(
                token,
                &AnchoredStagingCustodyAuthority::witness(),
            )),
            open: Some(open),
        })
    }
}

impl AnchoredRecordStagingSession {
    pub const MAX_BATCH_MEMBERS: usize = MAXIMUM_STAGE_BATCH_MEMBERS;
    pub const MAX_BATCH_BYTES: u64 = 4 << 20;

    pub const fn target(&self) -> AnchoredRecordName {
        self.target
    }
    pub const fn expected_generation(&self) -> u64 {
        self.expected_generation
    }
    /// Chunks this session made durable and ledgered.
    pub const fn staged_chunks(&self) -> usize {
        self.staged
    }

    /// Makes one new chunk durable and records it in the ledger.
    ///
    /// The chunk is verified (key, size) exactly as a publication's new
    /// member is, and placed as its variant asks (isolated or inline). When
    /// this returns, the chunk's bytes are dropped, so the caller may release
    /// their reservation before serializing the next chunk.
    pub fn stage(
        &mut self,
        records: &AnchoredRecords<'_>,
        chunk: AnchoredRecordMember,
        interruption: Option<worth_execution::ExecutionInterruptionView>,
    ) -> Result<AnchoredRecordStagedMember, Failure> {
        let mut staged = self.stage_batch(records, vec![chunk], interruption)?;
        Ok(staged
            .pop()
            .expect("a one-member stage produces one locator"))
    }

    /// Makes one bounded batch durable with one ledger advance. The receipt
    /// carries one handle per input, in input order. Single members can use
    /// the normal record limit, while batches share a smaller byte ceiling.
    pub fn stage_batch(
        &mut self,
        records: &AnchoredRecords<'_>,
        chunks: Vec<AnchoredRecordMember>,
        interruption: Option<worth_execution::ExecutionInterruptionView>,
    ) -> Result<Vec<AnchoredRecordStagedMember>, Failure> {
        self.require_receiver(records)?;
        let count = chunks.len();
        self.admit_batch(&chunks)?;
        let members = self.ledger_members_with(records, chunks)?;
        let publication = AnchoredRecordPublication::new(
            ledger_name(),
            self.ledger_generation,
            self.descriptor.clone(),
            self.placement,
            self.deadline,
        )
        .with_members(members)
        .with_staging_role(StagingRole::LedgerAppend);
        let receipt = records
            .publish_observing(publication, interruption.map(Arc::new))
            .map_err(superseded_on_conflict)?;
        let locators = receipt.members();
        let staged = locators[locators.len() - count..]
            .iter()
            .map(|locator| AnchoredRecordStagedMember::new(self.token, *locator))
            .collect();
        self.ledger_generation = receipt.version().generation();
        self.staged += count;
        Ok(staged)
    }

    fn admit_batch(&self, chunks: &[AnchoredRecordMember]) -> Result<(), Failure> {
        let count = chunks.len();
        if count == 0 {
            return Err(Failure::Staging(Refusal::EmptyBatch));
        }
        if count > Self::MAX_BATCH_MEMBERS {
            return Err(Failure::TooManyMembers { members: count });
        }
        if count > MAXIMUM_STAGED_CHUNKS - self.staged {
            return Err(Failure::TooManyMembers {
                members: self.staged + count,
            });
        }
        let mut keys = BTreeSet::new();
        let mut bytes = 0_u64;
        for chunk in chunks {
            let written = chunk
                .written()
                .ok_or(Failure::Staging(Refusal::NotNewContent))?;
            if !keys.insert(written.key) {
                return Err(Failure::Staging(Refusal::DuplicateContent));
            }
            bytes = bytes.saturating_add(written.bytes.len() as u64);
        }
        if count > 1 && bytes > Self::MAX_BATCH_BYTES {
            return Err(Failure::Batch(RecordAppendDenial::BatchByteLimitExceeded {
                required_bytes: bytes,
                maximum_bytes: Self::MAX_BATCH_BYTES,
            }));
        }
        Ok(())
    }

    /// Releases every record this session staged. The target is untouched.
    pub fn abort(
        mut self,
        records: &AnchoredRecords<'_>,
    ) -> Result<AnchoredRecordStagingReclamation, Failure> {
        self.require_receiver(records)?;
        let reclaimed = if self.staged == 0 {
            AnchoredRecordStagingReclamation::Nothing
        } else {
            let owned = Some((self.token, self.ledger_generation));
            records
                .empty_ledger(owned, self.placement, self.deadline)?
                .0
        };
        self.terminate(StagingDisposition::Aborted);
        Ok(reclaimed)
    }

    /// Carry the prior frame as a predecessor link, then write the new batch.
    fn ledger_members_with(
        &self,
        records: &AnchoredRecords<'_>,
        chunks: Vec<AnchoredRecordMember>,
    ) -> Result<Vec<AnchoredRecordMember>, Failure> {
        let reader = records.reader().map_err(Failure::Read)?;
        let ledger = records.ledger(&reader).map_err(Failure::Read)?;
        if ledger.as_ref().map_or(0, |ledger| ledger.generation()) != self.ledger_generation {
            return Err(Failure::Staging(Refusal::Superseded));
        }
        let mut members = Vec::with_capacity(chunks.len() + usize::from(ledger.is_some()));
        if let Some(ledger) = &ledger {
            if ledger.holds_staged_records() && !ledger.owned_by(self.token) {
                return Err(Failure::Staging(Refusal::Superseded));
            }
            members.push(AnchoredRecordMember::Carried {
                locator: ledger.frame(),
            });
        }
        members.extend(chunks);
        Ok(members)
    }

    /// Verifies that this session is still open and belongs to `records`.
    pub fn verify_open(&self, records: &AnchoredRecords<'_>) -> Result<(), Failure> {
        self.require_receiver(records)
    }

    /// Refuses a receiver of another runtime or incarnation, or an already
    /// finalized or aborted session.
    pub(super) fn require_receiver(&self, records: &AnchoredRecords<'_>) -> Result<(), Failure> {
        let owner = records.runtime.anchored_publication_owner();
        if self.runtime != records.runtime.runtime_identity()
            || !Weak::ptr_eq(&self.owner, &Arc::downgrade(&owner))
        {
            return Err(Failure::Staging(Refusal::ForeignSession));
        }
        if self.custody.is_none() {
            return Err(Failure::Staging(Refusal::Superseded));
        }
        Ok(())
    }

    /// Ends the session's custody and frees the runtime's staging slot, so a
    /// finalized session never blocks the next one.
    pub(super) fn terminate(&mut self, disposition: StagingDisposition) {
        if let Some(custody) = self.custody.take() {
            let _receipt = custody.terminate(disposition);
        }
        drop(self.open.take());
    }
}

impl Drop for AnchoredRecordStagingSession {
    fn drop(&mut self) {
        self.terminate(StagingDisposition::Abandoned);
    }
}

/// A ledger generation conflict means another owner moved the ledger.
fn superseded_on_conflict(failure: Failure) -> Failure {
    match failure {
        Failure::GenerationConflict { .. } => Failure::Staging(Refusal::Superseded),
        failure => failure,
    }
}
