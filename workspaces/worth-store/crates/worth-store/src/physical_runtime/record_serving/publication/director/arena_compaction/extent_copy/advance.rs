use super::super::super::{
    root_state::RootStateOwner, selected_segment_rewrite::damaged, PhysicalRecordSubmission,
};
use super::super::{extent_record_rewrite::current_extent_source, ArenaCompactionOwner};
use super::begin::copy_source_cursor;
use super::{evidence::CopyWriteAccumulator, AdoptedExtentCopy, CompletedExtentCopy};
use crate::physical_runtime::durability::DurableMaintenanceReceipt;
use crate::physical_runtime::record_serving::{
    access::extent_rewrite_source::ExtentRewriteCursor, arena::ArenaReservation,
};
use crate::physical_runtime::record_serving::{RecordAppendDenial, RecordAppendError};
use crate::physical_runtime::PreparedPhysicalMutation;
use sha2::{Digest, Sha256};
use worth_store_physical_format::{
    DurableExtentRecordPlacement, PhysicalExtentCopyIntent, PhysicalExtentCopyRecord,
    RecordFrameCoordinate,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalExtentCopyPhase {
    Hashing,
    DurableIntent,
    Copying,
    Manifest,
    Synchronizing,
    Verifying,
    ReadyForAdoption,
    InspectionRequired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalExtentCopyProgress {
    pub operation: [u8; 32],
    pub phase: PhysicalExtentCopyPhase,
    pub completed_payload_bytes: u64,
    pub logical_bytes: u64,
}

impl ExtentCopySession {
    pub(super) fn progress(&self) -> PhysicalExtentCopyProgress {
        PhysicalExtentCopyProgress {
            operation: self.prepared.idempotency_identity().bytes(),
            phase: self.phase,
            completed_payload_bytes: self.completed,
            logical_bytes: self.source.payload_bytes(),
        }
    }
}

impl PhysicalRecordSubmission {
    /// Advances at most one admitted source/destination frame. The director,
    /// not this borrowed poll, retains every unresolved copy obligation.
    pub fn advance_extent_copy(&self) -> Result<PhysicalExtentCopyProgress, RecordAppendError> {
        let director = self.director.upgrade().ok_or(RecordAppendError::Denied(
            RecordAppendDenial::PublicationAuthorityReleased,
        ))?;
        director.compaction.advance_extent_copy(&director.roots)
    }
}

impl ArenaCompactionOwner {
    fn advance_extent_copy(
        &self,
        roots: &RootStateOwner,
    ) -> Result<PhysicalExtentCopyProgress, RecordAppendError> {
        let mut slot = self.lock_copy_session();
        let session = slot.as_mut().ok_or_else(damaged)?;
        {
            let obligation = self.lock_copy_obligation();
            let state = obligation
                .as_ref()
                .ok_or_else(damaged)?
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if state.resolution_requested.is_some() || state.inspection {
                return Err(damaged());
            }
            state.source_lease.require_live().map_err(|_| damaged())?;
        }
        match session.phase {
            PhysicalExtentCopyPhase::Hashing => {
                if session
                    .hash_quantum()
                    .map_err(RecordAppendError::StreamFailed)?
                {
                    let digest = session.digest.clone().finalize().into();
                    session.intent = Some(
                        PhysicalExtentCopyIntent::new_with_target_tier(
                            roots.format.declaration(),
                            session.prepared.idempotency_identity().bytes(),
                            session.prepared.source_root_generation(),
                            session.source,
                            session.reservation.range(),
                            session.cursor.manifest().alignment(),
                            digest,
                            session.target_tier,
                        )
                        .ok_or_else(damaged)?,
                    );
                    session.phase = PhysicalExtentCopyPhase::DurableIntent;
                }
            }
            PhysicalExtentCopyPhase::DurableIntent => {
                // Unrelated append publications do not invalidate the source hash.
                let (current, _) = roots.root_owner.snapshot();
                if !session.intent_escaped
                    && current_extent_source(roots, &current, session.source.record())?
                        != session.source
                {
                    return Err(RecordAppendError::Denied(
                        RecordAppendDenial::RewriteSpanNotLive,
                    ));
                }
                let payload = session.intent_payload();
                if session.durable.is_none() {
                    session.reservation.expose_to_wal();
                    let durable = self.append_copy_intent(roots, session, &payload)?;
                    session.durable = Some(durable);
                }
                session.cursor = copy_source_cursor(roots, session.source, &session.allocation)?;
                session.writes = Some(CopyWriteAccumulator::new(
                    session.intent.unwrap(),
                    session.durable.as_ref().unwrap().interval().2,
                ));
                session.completed = 0;
                session.digest = Sha256::new();
                session.phase = PhysicalExtentCopyPhase::Copying;
            }
            PhysicalExtentCopyPhase::Copying => self.copy_frame_quantum(roots, session)?,
            PhysicalExtentCopyPhase::Manifest => self.copy_manifest_quantum(roots, session)?,
            PhysicalExtentCopyPhase::Synchronizing => {
                self.synchronize_extent_copy(roots, session)?
            }
            PhysicalExtentCopyPhase::Verifying => self.verify_copy_quantum(roots, session)?,
            PhysicalExtentCopyPhase::ReadyForAdoption => {}
            PhysicalExtentCopyPhase::InspectionRequired => return Err(damaged()),
        }
        Ok(session.progress())
    }

    fn append_copy_intent(
        &self,
        roots: &RootStateOwner,
        session: &mut ExtentCopySession,
        payload: &[u8],
    ) -> Result<crate::physical_runtime::durability::DurableMaintenanceReceipt, RecordAppendError>
    {
        use crate::physical_runtime::durability::ScheduledMaintenanceDenial;
        let digest: [u8; 32] = Sha256::digest(payload).into();
        match roots.wal.append_scheduled_maintenance_receipt(payload) {
            Ok(receipt) => {
                session.intent_escaped = true;
                self.retain_copy_intent(session, receipt.interval().2, digest)?;
                if receipt.payload_digest() != digest {
                    return Err(damaged());
                }
                Ok(receipt)
            }
            Err(ScheduledMaintenanceDenial::NotStarted(_)) => {
                if !session.intent_escaped {
                    session.reservation.wal_proven_no_effect();
                }
                Err(RecordAppendError::Denied(
                    RecordAppendDenial::PhysicalPressure,
                ))
            }
            Err(ScheduledMaintenanceDenial::WrittenAwaitingBarrier { interval }) => {
                session.intent_escaped = true;
                self.retain_copy_intent(session, interval.2, digest)?;
                Err(RecordAppendError::Denied(
                    RecordAppendDenial::PhysicalPressure,
                ))
            }
            Err(_) => {
                session.intent_escaped = true;
                session.phase = PhysicalExtentCopyPhase::InspectionRequired;
                if let Some(runtime) = roots.runtime.upgrade() {
                    runtime.health.revoke();
                }
                Err(damaged())
            }
        }
    }

    fn retain_copy_intent(
        &self,
        session: &ExtentCopySession,
        lsn: u64,
        digest: [u8; 32],
    ) -> Result<(), RecordAppendError> {
        let slot = self.lock_copy_obligation();
        let mut obligation = slot
            .as_ref()
            .ok_or_else(damaged)?
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let intent = session.intent.ok_or_else(damaged)?;
        let binding = (intent, lsn, digest);
        if obligation.operation != intent.operation()
            || obligation.intent.is_some_and(|prior| prior != binding)
        {
            return Err(damaged());
        }
        obligation.intent = Some(binding);
        Ok(())
    }

    pub(in super::super::super) fn take_completed_extent_copy(
        &self,
    ) -> Result<
        (
            crate::physical_runtime::PreparedPhysicalMutation,
            CompletedExtentCopy,
        ),
        RecordAppendError,
    > {
        let mut slot = self.lock_copy_session();
        if slot
            .as_ref()
            .is_none_or(|copy| copy.phase != PhysicalExtentCopyPhase::ReadyForAdoption)
        {
            return Err(damaged());
        }
        let copy = slot
            .take()
            .expect("complete session was checked under its mutex");
        let obligation_slot = self.lock_copy_obligation();
        let obligation = super::obligation::CopyCapabilityHold::issue(
            obligation_slot.as_ref().ok_or_else(damaged)?,
        )
        .map_err(|_| damaged())?;
        let intent = copy.intent.expect("completed copy has durable intent");
        let writes = copy
            .writes
            .expect("completed copy has receipts")
            .finish(intent.chunk_count() + 1)
            .map_err(|_| damaged())?;
        Ok((
            copy.prepared,
            CompletedExtentCopy {
                proof: AdoptedExtentCopy {
                    intent,
                    durable: copy.durable.expect("completed copy retains WAL receipt"),
                    writes,
                    synchronization: copy
                        .synchronization
                        .expect("complete follows synchronization"),
                    obligation,
                },
                reservation: copy.reservation,
            },
        ))
    }
}

pub(in super::super::super) struct ExtentCopySession {
    pub(super) producer: CopyProducer,
    pub(super) prepared: PreparedPhysicalMutation,
    pub(super) source: DurableExtentRecordPlacement,
    pub(super) target_tier: worth_store_physical_format::PhysicalTierClass,
    pub(super) reservation: ArenaReservation,
    pub(super) allocation: crate::physical_runtime::cache::staging::ForegroundWriteAllocationGrant,
    pub(super) cursor: ExtentRewriteCursor,
    pub(super) digest: Sha256,
    pub(super) completed: u64,
    pub(super) intent: Option<PhysicalExtentCopyIntent>,
    pub(super) durable: Option<DurableMaintenanceReceipt>,
    pub(super) writes: Option<CopyWriteAccumulator>,
    pub(super) next_ordinal: u32,
    pub(super) pending: Option<(RecordFrameCoordinate, Vec<u8>)>,
    pub(super) synchronization: Option<super::ExtentCopySynchronization>,
    pub(super) verified_membership:
        Option<worth_store_physical_format::integrity::IntegrityValidatedExtentMembership>,
    pub(super) intent_escaped: bool,
    pub(super) phase: PhysicalExtentCopyPhase,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super::super) enum CopyProducer {
    ArenaEvacuation,
    BlobMovement,
}

impl ExtentCopySession {
    pub(super) fn intent_payload(&self) -> Vec<u8> {
        PhysicalExtentCopyRecord::Intent(self.intent.expect("intent phase has exact geometry"))
            .encode()
    }
    pub(super) fn hash_quantum(
        &mut self,
    ) -> Result<bool, crate::physical_runtime::record_serving::RecordStreamFailure> {
        match self.cursor.next_chunk(&self.allocation)? {
            Some(bytes) => {
                self.digest.update(bytes);
                self.completed += bytes.len() as u64;
                Ok(false)
            }
            None => Ok(true),
        }
    }
}
