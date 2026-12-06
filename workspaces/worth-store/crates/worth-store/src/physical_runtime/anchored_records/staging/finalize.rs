//! Finalizing a staging session: the target's value, adopting the staged
//! members it lists, published as an ordinary publication whose anchor step
//! also empties the ledger.
use std::sync::Arc;

use super::super::publication::operation::{
    AnchoredRecordOperationFailure, AnchoredRecordPublicationStart,
};
use super::super::{
    AnchoredRecordPublication, AnchoredRecordPublicationFailure, AnchoredRecordPublished,
    AnchoredRecords,
};
use super::role::{StagedAdoption, StagingRole};
use super::session::{AnchoredRecordStagingSession, StagingDisposition};
use super::AnchoredRecordStagingRefusal as Refusal;

type Failure = AnchoredRecordPublicationFailure;

impl AnchoredRecordStagingSession {
    /// Starts the caller-driven publication of the session's final value.
    ///
    /// `publication` must replace this session's target at its expected
    /// generation. Its `Staged` members must come from this session; its
    /// `Carried` members from the target's current value; new members are
    /// written as by any publication. A refusal has no effect and leaves the
    /// session open, so a busy door may be retried.
    pub fn start_finalize(
        &mut self,
        records: &AnchoredRecords<'_>,
        publication: AnchoredRecordPublication,
        interruption: worth_execution::ExecutionInterruptionView,
    ) -> AnchoredRecordPublicationStart {
        match self.adopting(records, publication) {
            Ok(publication) => {
                let start = records.admit_publication(publication, Some(Arc::new(interruption)));
                self.settle_custody(&start);
                start
            }
            Err(failure) => AnchoredRecordPublicationStart::Refused(
                AnchoredRecordOperationFailure::Publication(failure),
            ),
        }
    }

    /// `start_finalize`, driven to its outcome on this thread.
    pub fn finalize(
        &mut self,
        records: &AnchoredRecords<'_>,
        publication: AnchoredRecordPublication,
    ) -> Result<AnchoredRecordPublished, Failure> {
        let publication = self.adopting(records, publication)?;
        let published = records.publish_observing(publication, None)?;
        self.terminate(StagingDisposition::Finalized);
        Ok(published)
    }

    /// Binds `publication` to this session after checking it names the
    /// session's own target and generation.
    fn adopting(
        &self,
        records: &AnchoredRecords<'_>,
        publication: AnchoredRecordPublication,
    ) -> Result<AnchoredRecordPublication, Failure> {
        self.require_receiver(records)?;
        if publication.name() != self.target
            || publication.expected_generation() != self.expected_generation
        {
            return Err(Failure::Staging(Refusal::SessionMismatch));
        }
        if self.staged == 0 {
            return Ok(publication);
        }
        Ok(
            publication.with_staging_role(StagingRole::Adopt(StagedAdoption {
                token: self.token,
                ledger_generation: self.ledger_generation,
            })),
        )
    }

    /// An admitted or already durable final value ends the session's custody.
    fn settle_custody(&mut self, start: &AnchoredRecordPublicationStart) {
        match start {
            AnchoredRecordPublicationStart::Ready { .. }
            | AnchoredRecordPublicationStart::AlreadyPublished(_) => {
                self.terminate(StagingDisposition::Finalized);
            }
            AnchoredRecordPublicationStart::Refused(_) => {}
        }
    }
}
