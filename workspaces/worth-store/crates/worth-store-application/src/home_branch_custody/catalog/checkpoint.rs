//! Capture a journal cut and resume from the selected Home checkpoint.
use std::sync::PoisonError;

use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};

use super::{CustodyLedger, CustodyState, Denial, HomeBranchCustody};
use crate::frame_encoding::EncodedHomeFrame;
use crate::home_branch_custody::{
    record::{digest, MAXIMUM_FRAME_BYTES},
    record_decode::decode,
};

impl HomeBranchCustody {
    pub(crate) fn checkpoint(
        &self,
        world: &worth_runtime_world::facade::PreparedWorldCheckpoint,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<EncodedHomeFrame, Denial> {
        self.readmit(request)?;
        let mut slot = self.state();
        let state = slot.as_mut().ok_or(Denial::OwnerUnavailable)?;
        self.settle_unresolved(request, state)?;
        state.ledger.checkpoint(world, request)
    }

    /// Open the selected custody cut and fold only its uncovered successor
    /// frames. The cut must name the exact journal prefix it represents.
    pub fn readmit(&self, request: &ExecutionRequest<'_, '_>) -> Result<(), Denial> {
        let mut slot = self.state();
        let Some(journal) = &self.journal else {
            return Ok(());
        };
        if slot.is_some() {
            return Ok(());
        }
        let mut source = self.selected.lock().unwrap_or_else(PoisonError::into_inner);
        let serving = self.serving.upgrade().ok_or(Denial::OwnerUnavailable)?;
        let selected = source
            .as_ref()
            .ok_or(Denial::OwnerUnavailable)?
            .selected(&serving, request)
            .map_err(|cause| Denial::Checkpoint(Box::new(cause)))?;
        let (mut ledger, checkpoint_memory) = match selected {
            Some(selected) => CustodyLedger::from_checkpoint(request, selected.branch_custody())?,
            None => (CustodyLedger::default(), None),
        };
        if ledger.position() != 0 {
            let cut = ledger.position();
            let frame = journal
                .read_frame(request, cut, MAXIMUM_FRAME_BYTES)?
                .ok_or(Denial::Malformed)?;
            if digest(&frame) != ledger.digest()
                || decode(self.home, cut, &frame)?.0 != ledger.audit_count() as u64
            {
                return Err(Denial::Malformed);
            }
        }
        let mut memory = Vec::new();
        memory.extend(checkpoint_memory);
        loop {
            let position = ledger.position().checked_add(1).ok_or(Denial::Malformed)?;
            let Some(frame) = journal.read_frame(request, position, MAXIMUM_FRAME_BYTES)? else {
                break;
            };
            let retained = reserve_record(request, frame.len())?;
            let (count, record) = decode(self.home, position, &frame)?;
            if count != ledger.audit_count() as u64 + u64::from(record.audit().is_some()) {
                return Err(Denial::Malformed);
            }
            ledger.apply(position, digest(&frame), record)?;
            memory.extend(retained);
        }
        journal.admit_prefix(ledger.position(), ledger.digest(), request)?;
        source.take();
        *slot = Some(CustodyState {
            ledger,
            memory,
            ..CustodyState::default()
        });
        Ok(())
    }
}

pub(super) fn reserve_record(
    request: &ExecutionRequest<'_, '_>,
    frame_bytes: usize,
) -> Result<Option<ExecutionMemoryReservation>, Denial> {
    // A frame's retained record and lookup entries may be larger than its wire
    // form. Include the journal frame, decoded values and table/node overhead.
    let bytes = (frame_bytes as u64)
        .checked_mul(16)
        .ok_or(Denial::Malformed)?;
    request
        .reserve_retained_memory(bytes)
        .map_err(Denial::Execution)
}
