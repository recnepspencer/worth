//! Admit one custody record before publication, then keep its exact bytes and
//! funding until its fate can be read.
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};

use super::{CustodyState, Denial, HomeBranchCustody};
use crate::application_home::home_branch_custody::record::{self, CustodyRecord};
use worth_store_application::{
    ApplicationQueryJournal, QueryJournalPublicationOutcome as Physical,
};

pub(super) struct PendingCustodyRecord {
    position: u64,
    record: CustodyRecord,
    frame: Vec<u8>,
    funding: Option<ExecutionMemoryReservation>,
}

impl HomeBranchCustody {
    pub(super) fn settle_unresolved(
        &self,
        request: &ExecutionRequest<'_, '_>,
        state: &mut CustodyState,
    ) -> Result<(), Denial> {
        if let Some(earlier) = state.unresolved.take() {
            let frontier = match &earlier.record {
                CustodyRecord::ReviewOpened { frontier_pin, .. }
                | CustodyRecord::ReviewImported { frontier_pin, .. } => Some(*frontier_pin),
                CustodyRecord::RedoTipPinned { tip, .. } => Some(tip.frontier_pin),
                CustodyRecord::ReviewMaterialized { candidate, .. } => Some(candidate.frontier_pin),
                _ => None,
            };
            match self.write_pending(request, state, earlier) {
                Ok(_) => {}
                Err(cause) => {
                    if state.unresolved.is_none() {
                        state.review_pin_releases.extend(frontier);
                    }
                    if !matches!(cause, Denial::RecordNotWritten) {
                        self.drain_review_frontiers(state);
                        return Err(cause);
                    }
                }
            }
        }
        self.drain_review_frontiers(state);
        Ok(())
    }

    /// Write one record at the next position and fold it. A record whose fate
    /// this request did not learn stays with the catalog, to be settled first.
    pub(super) fn write(
        &self,
        request: &ExecutionRequest<'_, '_>,
        state: &mut CustodyState,
        record: CustodyRecord,
    ) -> Result<u64, Denial> {
        let position = state
            .ledger
            .position()
            .checked_add(1)
            .ok_or(Denial::Malformed)?;
        let audit_count = state.ledger.audit_count() as u64 + u64::from(record.audit().is_some());
        let funding = super::checkpoint::reserve_record(
            request,
            record::encoded_size(self.home, position, audit_count, &record),
        )?;
        let frame = record::encode(self.home, position, audit_count, &record);
        let pending = PendingCustodyRecord {
            position,
            record,
            frame,
            funding,
        };
        self.write_pending(request, state, pending)
    }

    fn write_pending(
        &self,
        request: &ExecutionRequest<'_, '_>,
        state: &mut CustodyState,
        pending: PendingCustodyRecord,
    ) -> Result<u64, Denial> {
        let PendingCustodyRecord {
            position,
            record,
            frame,
            funding,
        } = pending;
        if let Some(journal) = &self.journal {
            match settle(journal, request, position, &frame) {
                Ok(()) => {}
                Err(cause @ (Denial::Execution(_) | Denial::PublicationUnresolved)) => {
                    state.unresolved = Some(PendingCustodyRecord {
                        position,
                        record,
                        frame,
                        funding,
                    });
                    return Err(cause);
                }
                Err(cause) => return Err(cause),
            }
        }
        let released = match &record {
            CustodyRecord::ReviewCancelled { review, .. }
            | CustodyRecord::SettlementLanded { review, .. } => {
                let entry = state.ledger.review(*review)?;
                state
                    .review_pin_releases
                    .extend(entry.candidate.map(|candidate| candidate.frontier_pin));
                Some(entry.frontier_pin)
            }
            CustodyRecord::RedoTipReleased { branch } => state
                .ledger
                .undo_history()
                .redo_tip(*branch)
                .map(|tip| tip.frontier_pin),
            _ => None,
        };
        (state.ledger).apply(position, record::digest(&frame), record)?;
        state.review_pin_releases.extend(released);
        state.memory.extend(funding);
        Ok(position)
    }
}

/// Drive one record to its fate on the calling request.
fn settle(
    journal: &ApplicationQueryJournal,
    request: &ExecutionRequest<'_, '_>,
    position: u64,
    frame: &[u8],
) -> Result<(), Denial> {
    loop {
        match journal.advance(request, position, frame) {
            Physical::Committed { .. } => return Ok(()),
            Physical::ProvenNoEffect { position, digest } => {
                journal.acknowledge_no_effect(position, digest)?;
                return Err(Denial::RecordNotWritten);
            }
            Physical::Refused(cause) => return Err(cause.into()),
            Physical::Unresolved => return Err(Denial::PublicationUnresolved),
            Physical::Pending => {
                request.consult().map_err(Denial::Execution)?;
                std::thread::yield_now();
            }
        }
    }
}
