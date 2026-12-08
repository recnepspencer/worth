//! The live custody fold at a journal cut. Audit bodies stay in the journal.
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};

use super::{CustodyLedger, Denial, HomeReviewId};
use crate::application_home::home_branch_custody::{
    record::encode_import,
    record_decode::decode_import,
    wire::{Frame, Input},
};
use worth_store_application::{encode_home_frame, EncodedHomeFrame};

mod promotion;
mod review;

const MAGIC: &[u8; 8] = b"WCUSTD03";

impl CustodyLedger {
    pub(in crate::application_home::home_branch_custody) fn checkpoint(
        &self,
        world: &worth_runtime_world::facade::PreparedWorldCheckpoint,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<EncodedHomeFrame, Denial> {
        let mut size = 0;
        self.emit_checkpoint(world, &mut Frame::Measure(&mut size));
        if size > 1 << 30 {
            return Err(Denial::Malformed);
        }
        encode_home_frame(size, request, |bytes| {
            self.emit_checkpoint(world, &mut Frame::Write(bytes))
        })
        .map_err(Denial::Execution)
    }

    fn emit_checkpoint(
        &self,
        world: &worth_runtime_world::facade::PreparedWorldCheckpoint,
        frame: &mut Frame<'_>,
    ) {
        frame.bytes(MAGIC);
        frame.u64(self.position);
        frame.bytes(&self.digest);
        frame.u64(self.audit_count() as u64);
        self.emit_reviews(world, frame);
        self.emit_promotions(frame);
        self.occurrences.emit_checkpoint(frame);
        self.undo_history.emit_checkpoint(frame);
        frame.u64(self.imports.len() as u64);
        for import in &self.imports {
            frame.u64(import.review.0);
            encode_import(&import.import, frame);
        }
        frame.u64(self.navigations.len() as u64);
        for (&(incarnation, revision), digest) in &self.navigations {
            frame.u64(incarnation);
            frame.u64(revision);
            frame.bytes(digest);
        }
    }

    pub(in crate::application_home::home_branch_custody) fn from_checkpoint(
        request: &ExecutionRequest<'_, '_>,
        bytes: &[u8],
    ) -> Result<(Self, Option<ExecutionMemoryReservation>), Denial> {
        let mut input = Input(bytes);
        if input.take(MAGIC.len())? != MAGIC {
            return Err(Denial::Malformed);
        }
        let position = input.u64()?;
        let digest = input.array()?;
        let audit_prefix = usize::try_from(input.u64()?).map_err(|_| Denial::Malformed)?;
        if audit_prefix as u64 > position || (position == 0 && digest != [0; 32]) {
            return Err(Denial::Malformed);
        }
        // Each serialized row has at most its owned bytes plus fixed table
        // metadata. Account for the separate lookup indexes on the fold.
        let backing = (input.0.len() as u64)
            .checked_mul(16)
            .ok_or(Denial::Malformed)?;
        let memory = request
            .reserve_retained_memory(backing)
            .map_err(Denial::Execution)?;
        let mut ledger = Self {
            position,
            digest,
            audit_prefix,
            audit_cut: position,
            ..Self::default()
        };
        ledger.restore_reviews(request, &mut input)?;
        ledger.restore_promotions(request, &mut input)?;
        ledger.occurrences.restore_checkpoint(request, &mut input)?;
        ledger
            .undo_history
            .restore_checkpoint(request, &mut input)?;
        ledger.restore_imports(request, &mut input)?;
        ledger.restore_navigations(request, &mut input)?;
        if !input.0.is_empty() {
            return Err(Denial::Malformed);
        }
        Ok((ledger, memory))
    }

    fn restore_imports(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
        input: &mut Input<'_>,
    ) -> Result<(), Denial> {
        for _ in 0..input.rows(8 + 32)? {
            request.consult().map_err(Denial::Execution)?;
            let review = HomeReviewId(input.u64()?);
            if !self.reviews.contains_key(&review)
                || self
                    .imports
                    .last()
                    .is_some_and(|prior| prior.review >= review)
            {
                return Err(Denial::Malformed);
            }
            let import = decode_import(input)?;
            self.imports
                .push(super::HomeImportedReview { review, import });
        }
        Ok(())
    }

    fn restore_navigations(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
        input: &mut Input<'_>,
    ) -> Result<(), Denial> {
        for _ in 0..input.rows(48)? {
            request.consult().map_err(Denial::Execution)?;
            let key = (input.u64()?, input.u64()?);
            if self
                .navigations
                .last_key_value()
                .is_some_and(|(prior, _)| *prior >= key)
            {
                return Err(Denial::Malformed);
            }
            self.navigations.insert(key, input.array()?);
        }
        Ok(())
    }
}
