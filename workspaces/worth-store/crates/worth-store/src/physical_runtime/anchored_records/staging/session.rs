//! One staging session: opening it, staging chunks one at a time, and
//! aborting it. Finalizing lives in `finalize`.
use std::sync::{Arc, Mutex, Weak};

use worth_proof::{LinearResource, TerminalState};

use super::super::{
    AnchoredRecordMember, AnchoredRecordName, AnchoredRecordPublication,
    AnchoredRecordPublicationFailure, AnchoredRecordState, AnchoredRecords,
};
use super::ledger::{ledger_name, session_descriptor};
use super::member::{AnchoredRecordStagedMember, StagingToken};
use super::reclamation::AnchoredRecordStagingReclamation;
use super::role::StagingRole;
use super::AnchoredRecordStagingRefusal as Refusal;
use crate::physical_runtime::{
    AdmittedRecordPlacementPolicy, PhysicalMutationDeadline, RuntimeIdentity,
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
    /// their reservation before serializing the next chunk: staging holds one
    /// chunk plus the ledger's locator table, never the staged total.
    pub fn stage(
        &mut self,
        records: &AnchoredRecords<'_>,
        chunk: AnchoredRecordMember,
        interruption: Option<worth_execution::ExecutionInterruptionView>,
    ) -> Result<AnchoredRecordStagedMember, Failure> {
        self.require_receiver(records)?;
        if chunk.written().is_none() {
            return Err(Failure::Staging(Refusal::NotNewContent));
        }
        let members = self.ledger_members_with(records, chunk)?;
        let publication = AnchoredRecordPublication::new(
            ledger_name(),
            self.ledger_generation,
            self.descriptor.clone(),
            self.placement,
            self.deadline,
        )
        .with_members(members)
        .with_staging_role(StagingRole::Ledger);
        let receipt = records
            .publish_observing(publication, interruption.map(Arc::new))
            .map_err(superseded_on_conflict)?;
        let locator = *receipt
            .members()
            .last()
            .expect("a ledger step lists the chunk it staged last");
        self.ledger_generation = receipt.version().generation();
        self.staged += 1;
        Ok(AnchoredRecordStagedMember::new(self.token, locator))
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

    /// The ledger's current members and frame, carried, then the chunk.
    fn ledger_members_with(
        &self,
        records: &AnchoredRecords<'_>,
        chunk: AnchoredRecordMember,
    ) -> Result<Vec<AnchoredRecordMember>, Failure> {
        let reader = records.reader().map_err(Failure::Read)?;
        let ledger = records.ledger(&reader).map_err(Failure::Read)?;
        if ledger.as_ref().map_or(0, |ledger| ledger.generation()) != self.ledger_generation {
            return Err(Failure::Staging(Refusal::Superseded));
        }
        let carried = ledger
            .as_ref()
            .map_or(0, |ledger| ledger.members().len() + 1);
        let mut members = Vec::new();
        members
            .try_reserve_exact(carried + 1)
            .map_err(|_| Failure::TooManyMembers {
                members: carried + 1,
            })?;
        if let Some(ledger) = &ledger {
            members.extend(
                ledger
                    .members()
                    .iter()
                    .map(|locator| AnchoredRecordMember::Carried { locator: *locator }),
            );
            members.push(AnchoredRecordMember::Carried {
                locator: ledger.frame(),
            });
        }
        members.push(chunk);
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
