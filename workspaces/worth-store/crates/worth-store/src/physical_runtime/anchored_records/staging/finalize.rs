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
                let start = records.admit_staged_publication(
                    publication,
                    Some(Arc::new(interruption)),
                    &mut self.open,
                );
                self.finish_start(records, start)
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
        let start = records.admit_staged_publication(publication, None, &mut self.open);
        match self.finish_start(records, start) {
            AnchoredRecordPublicationStart::Ready {
                operation,
                recovery: _recovery,
            } => records.drive_to_completion(operation),
            AnchoredRecordPublicationStart::AlreadyPublished(receipt) => Ok(receipt),
            AnchoredRecordPublicationStart::Refused(cause) => Err(
                super::super::publication::refusal_to_publication_failure(cause),
            ),
        }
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

    /// An admitted final value transfers the staging slot to its operation and
    /// ends session custody. An already durable value empties any unused
    /// staged chunks from this session's ledger before ending custody.
    fn finish_start(
        &mut self,
        records: &AnchoredRecords<'_>,
        start: AnchoredRecordPublicationStart,
    ) -> AnchoredRecordPublicationStart {
        match start {
            AnchoredRecordPublicationStart::Ready { .. } => {
                self.terminate(StagingDisposition::Finalized);
                start
            }
            AnchoredRecordPublicationStart::AlreadyPublished(_) => {
                if self.staged > 0 {
                    match records.empty_ledger(
                        Some((self.token, self.ledger_generation)),
                        self.placement,
                        self.deadline,
                    ) {
                        Ok((_, generation)) => {
                            self.ledger_generation = generation;
                            self.staged = 0;
                        }
                        Err(failure) => {
                            return AnchoredRecordPublicationStart::Refused(
                                AnchoredRecordOperationFailure::Publication(failure),
                            );
                        }
                    }
                }
                self.terminate(StagingDisposition::Finalized);
                start
            }
            AnchoredRecordPublicationStart::Refused(_) => start,
        }
    }
}
