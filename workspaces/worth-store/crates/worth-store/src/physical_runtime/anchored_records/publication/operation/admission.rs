//! Admission and planning may read the selected value and hash all input bytes.
//! They hold only a short owner reservation, never its mutex across that work.
use super::super::super::staging::{
    ledger_name, AnchoredRecordStagingRefusal, OpenStaging, StagingRole,
};
use super::super::{
    admission::AdmittedMembers,
    batch_capacity::BatchCapacity,
    current::{CurrentDecision, RequestedPayload},
    member_writes::{MemberResolution, MemberWritePlan},
    AnchoredRecordHeader, AnchoredRecordPublication,
};
use super::*;
use crate::physical_runtime::{
    AdmittedRecordPlacementPolicy, PhysicalMutationDeadline, RecordAppendDenial,
};
use sha2::{Digest, Sha256};

pub(super) struct PublicationPlan {
    pub(super) name: super::super::super::AnchoredRecordName,
    pub(super) expected_generation: u64,
    pub(super) payload: Vec<u8>,
    pub(super) header: AnchoredRecordHeader,
    pub(super) members: MemberWritePlan,
    pub(super) resolution: MemberResolution,
    pub(super) placement: AdmittedRecordPlacementPolicy,
    pub(super) deadline: PhysicalMutationDeadline,
    pub(super) locators: Vec<AnchoredRecordMemberLocator>,
    pub(super) record_sha256: [u8; 32],
    /// Records the anchor advance stops routing (see `CurrentDecision`).
    pub(super) released: Arc<[worth_store_physical_format::PersistedRecordIdentity]>,
    /// The staging ledger the same anchor step empties, for a session's
    /// final value.
    pub(super) ledger: Option<super::super::super::staging::LedgerAdvance>,
    pub(super) _payload_memory: Option<worth_execution::ExecutionMemoryReservation>,
}
pub(super) struct FinalSelection {
    pub(super) name: super::super::super::AnchoredRecordName,
    pub(super) membership: super::super::super::membership::PreparedValueMembership,
    pub(super) record_sha256: [u8; 32],
    /// The emptied ledger value the same step selects.
    pub(super) ledger: Option<super::anchor_step::LedgerSelection>,
}
struct AdmissionReservation {
    owner: Arc<Mutex<AnchoredRecordState>>,
}
impl Drop for AdmissionReservation {
    fn drop(&mut self) {
        self.owner
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .admitting = false;
    }
}
impl AnchoredRecords<'_> {
    /// Hashes the input and may read the selected anchored value. Substrate
    /// I/O/allocation and short locks are cooperative, not hard real-time.
    pub fn start_publication(
        &self,
        publication: AnchoredRecordPublication,
        interruption: worth_execution::ExecutionInterruptionView,
    ) -> AnchoredRecordPublicationStart {
        self.admit_publication(publication, Some(Arc::new(interruption)))
    }
    pub(in crate::physical_runtime::anchored_records) fn admit_publication(
        &self,
        publication: AnchoredRecordPublication,
        interruption: Option<Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> AnchoredRecordPublicationStart {
        match self.plan_publication(publication, interruption, None) {
            Ok(start) => start,
            Err(failure) => AnchoredRecordPublicationStart::Refused(failure),
        }
    }
    pub(in crate::physical_runtime::anchored_records) fn admit_staged_publication(
        &self,
        publication: AnchoredRecordPublication,
        interruption: Option<Arc<worth_execution::ExecutionInterruptionView>>,
        staging_open: &mut Option<OpenStaging>,
    ) -> AnchoredRecordPublicationStart {
        match self.plan_publication(publication, interruption, Some(staging_open)) {
            Ok(start) => start,
            Err(failure) => AnchoredRecordPublicationStart::Refused(failure),
        }
    }
    fn plan_publication(
        &self,
        publication: AnchoredRecordPublication,
        interruption: Option<Arc<worth_execution::ExecutionInterruptionView>>,
        staging_open: Option<&mut Option<OpenStaging>>,
    ) -> Result<AnchoredRecordPublicationStart, AnchoredRecordOperationFailure> {
        type Failure = AnchoredRecordPublicationFailure;
        if let Some(stop) = interruption
            .as_ref()
            .and_then(|view| view.check_live().err())
        {
            return Err(AnchoredRecordOperationFailure::OriginalRequestStopped(stop));
        }
        if self
            .runtime
            .journal_registry()
            .reserves(publication.name.anchor())
        {
            return Err(Failure::ReservedForOrderedJournal.into());
        }
        if publication.payload.is_empty() {
            return Err(Failure::EmptyPayload.into());
        }
        let ledger_step = matches!(publication.staging, Some(StagingRole::Ledger));
        if (publication.name == ledger_name()) != ledger_step {
            return Err(Failure::Staging(AnchoredRecordStagingRefusal::ReservedLedger).into());
        }
        let owner = self.runtime.anchored_publication_owner();
        let (active_publication, busy) = {
            let mut state = owner.lock().unwrap_or_else(|p| p.into_inner());
            if state.unresolved.contains(&publication.name.anchor())
                || (publication.staging.is_some()
                    && state.unresolved.contains(&ledger_name().anchor()))
            {
                return Err(Failure::Unresolved.into());
            }
            let active_publication = state.active.as_ref().and_then(Weak::upgrade);
            let active = active_publication
                .as_ref()
                .is_some_and(|active| active.state().live);
            let busy = state.admitting || active;
            if !busy {
                state.admitting = true;
            }
            (active_publication, busy)
        };
        if busy {
            drop(active_publication);
            return Err(AnchoredRecordOperationFailure::Busy);
        }
        let _reservation = AdmissionReservation {
            owner: owner.clone(),
        };
        drop(active_publication);
        let name = publication.name;
        let capacity = BatchCapacity::of(self.runtime, publication.placement);
        let members = AdmittedMembers::admit(publication.members, capacity)?;
        let payload = RequestedPayload {
            sha256: Sha256::digest(&publication.payload).into(),
            bytes: publication.payload.len() as u64,
        };
        let (target, released, ledger) = match self.decide_against_current(
            name,
            publication.expected_generation,
            payload,
            &members,
            publication.staging.as_ref(),
        )? {
            CurrentDecision::AlreadyPublished(membership) => {
                return Ok(AnchoredRecordPublicationStart::AlreadyPublished(
                    AnchoredRecordPublished::AlreadyPublished(membership),
                ))
            }
            CurrentDecision::Replace {
                target,
                released,
                ledger,
            } => (target, released, ledger),
        };
        if !released.is_empty()
            || ledger
                .as_ref()
                .is_some_and(|ledger| !ledger.released.is_empty())
        {
            super::super::release_basis::establish(
                self.runtime,
                name,
                target,
                publication.deadline,
                interruption.as_ref(),
            )?;
        }
        let header = AnchoredRecordHeader::describe(
            name.anchor(),
            target,
            &publication.payload,
            members.len(),
        );
        let anchor_step_bytes = header.record_bytes()
            + ledger
                .as_ref()
                .map_or(0, super::anchor_step::ledger_frame_bytes);
        if anchor_step_bytes > capacity.bytes {
            return Err(Failure::Batch(RecordAppendDenial::BatchByteLimitExceeded {
                required_bytes: anchor_step_bytes,
                maximum_bytes: capacity.bytes,
            })
            .into());
        }
        let content = members.content_digest(name, target, payload.sha256);
        let runtime = self.runtime.runtime_identity();
        let (members, resolution) =
            MemberWritePlan::plan(members, name, target, content, runtime.get(), capacity)?;
        let identity = AnchoredRecordPublicationIdentity {
            runtime,
            name,
            generation: target,
            content,
        };
        let shared = Arc::new(PublicationShared {
            identity,
            owner: Arc::downgrade(&owner),
            state: Mutex::new(PublicationState {
                plan: Some(PublicationPlan {
                    name,
                    expected_generation: publication.expected_generation,
                    payload: publication.payload,
                    header,
                    members,
                    resolution,
                    placement: publication.placement,
                    deadline: publication.deadline,
                    locators: Vec::new(),
                    record_sha256: [0; 32],
                    released: Arc::from(released),
                    ledger,
                    _payload_memory: publication.payload_memory,
                }),
                final_selection: None,
                recovery_alive: true,
                prefix: Vec::new(),
                written_batches: 0,
                accepted: None,
                contents: Vec::new(),
                kind: AnchoredRecordStepKind::Members { batch_index: 0 },
                last_terminal: None,
                terminal: None,
                stopped: false,
                live: true,
                interruption,
                staging_open: staging_open.and_then(Option::take),
                returned_custody: None,
            }),
        });
        owner.lock().unwrap_or_else(|p| p.into_inner()).active = Some(Arc::downgrade(&shared));
        let custody =
            LinearResource::mint(identity, &AnchoredPublicationCustodyAuthority::witness());
        Ok(AnchoredRecordPublicationStart::Ready {
            operation: AnchoredRecordPublicationOperation {
                shared: shared.clone(),
                custody: Some(custody),
            },
            recovery: AnchoredRecordPublicationRecovery { shared },
        })
    }
}
