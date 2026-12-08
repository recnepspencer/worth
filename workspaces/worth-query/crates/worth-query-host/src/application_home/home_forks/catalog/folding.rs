//! Fund, publish and fold the fork journal's canonical records.
use super::{CatalogState, Denial, HomeForkCatalog, HomeForkLedger, Medium};
use crate::application_home::home_forks::ledger::reserve_entry;
use crate::application_home::home_forks::record::{self, HomeForkRecord, MAXIMUM_FRAME_BYTES};
use std::sync::Arc;
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};
use worth_store_application::{
    ApplicationQueryJournal, QueryJournalPublicationOutcome as Physical,
};

pub(super) struct PendingForkRecord {
    record: HomeForkRecord,
    memory: Option<Arc<ExecutionMemoryReservation>>,
}

impl PendingForkRecord {
    fn admit(request: &ExecutionRequest<'_, '_>, record: HomeForkRecord) -> Result<Self, Denial> {
        let memory = match &record {
            HomeForkRecord::Declared(manifest) => reserve_entry(request, manifest)?,
            _ => None,
        };
        Ok(Self { record, memory })
    }
}

impl HomeForkCatalog {
    /// Admit the selected fork snapshot and replay its subsequent journal.
    pub fn readmit(&self, request: &ExecutionRequest<'_, '_>) -> Result<(), Denial> {
        let mut slot = self.state();
        let Medium::Directory { journal, .. } = &self.medium else {
            return Ok(());
        };
        if slot.is_some() {
            return Ok(());
        }
        let mut ledger = journal
            .with_selected_checkpoint(request, |checkpoint| match checkpoint {
                Some(checkpoint) => HomeForkLedger::from_checkpoint(request, checkpoint),
                None => Ok(HomeForkLedger::default()),
            })
            .map_err(|cause| Denial::Checkpoint(Box::new(cause)))??;
        if ledger.position() != 0 {
            let frame = journal
                .read_frame(request, ledger.position(), MAXIMUM_FRAME_BYTES)?
                .ok_or(Denial::Malformed)?;
            if record::digest(&frame) != ledger.digest() {
                return Err(Denial::Malformed);
            }
        }
        loop {
            let position = ledger.position().checked_add(1).ok_or(Denial::Malformed)?;
            let Some(frame) = journal.read_frame(request, position, MAXIMUM_FRAME_BYTES)? else {
                break;
            };
            let record = record::decode(self.home, position, &frame)?;
            let admitted = PendingForkRecord::admit(request, record)?;
            ledger.apply(
                position,
                record::digest(&frame),
                admitted.record,
                admitted.memory,
            )?;
        }
        journal.readmit_prefix(ledger.position(), ledger.digest(), request)?;
        *slot = Some(CatalogState {
            ledger,
            unresolved: None,
        });
        Ok(())
    }

    pub(super) fn record(
        &self,
        request: &ExecutionRequest<'_, '_>,
        record: HomeForkRecord,
    ) -> Result<u64, Denial> {
        let mut slot = self.state();
        let state = slot.as_mut().ok_or(Denial::OwnerUnavailable)?;
        self.settle_unresolved(request, state)?;
        state.ledger.check(&record)?;
        let admitted = PendingForkRecord::admit(request, record)?;
        self.write(request, state, admitted)
    }

    /// Write one record at the next position and fold it. A record whose fate
    /// this request did not learn stays with the catalog, to be settled first.
    pub(super) fn write(
        &self,
        request: &ExecutionRequest<'_, '_>,
        state: &mut CatalogState,
        admitted: PendingForkRecord,
    ) -> Result<u64, Denial> {
        let position = state
            .ledger
            .position()
            .checked_add(1)
            .ok_or(Denial::Malformed)?;
        let frame = record::encode(self.home, position, &admitted.record);
        if let Medium::Directory { journal, .. } = &self.medium {
            match settle(journal, request, position, &frame) {
                Ok(()) => {}
                Err(cause @ (Denial::Execution(_) | Denial::PublicationUnresolved)) => {
                    state.unresolved = Some(admitted);
                    return Err(cause);
                }
                Err(cause) => return Err(cause),
            }
        }
        state.ledger.apply(
            position,
            record::digest(&frame),
            admitted.record,
            admitted.memory,
        )?;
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
