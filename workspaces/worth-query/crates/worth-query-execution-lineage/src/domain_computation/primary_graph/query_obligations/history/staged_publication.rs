//! Obligation frames staged to ride in the Home's next WAL member.
//!
//! A staged frame is prepared against the ledger as it reads once every frame
//! staged before it commits, and joins the history's staged list. Nothing is
//! admitted to the ledger until that frame's real receipt arrives; settlement
//! then cuts frames over in journal order. An ordinary publication settles
//! every staged frame first, publishing the Home's stage if it must, so the
//! admitted ledger never skips a frame.
use super::journal_publication::QueryObligationPublication;
use super::*;
use journal::*;
use worth_execution::ExecutionRequest;

impl QueryObligationPublication<'_> {
    /// Settles staged frames in order from their real receipts. With `force`,
    /// a frame still waiting publishes the Home's stage; without it, the first
    /// waiting frame and everything after it stay staged.
    pub fn settle_staged(
        &self,
        medium: &dyn QueryObligationsMedium,
        request: &ExecutionRequest<'_, '_>,
        force: bool,
    ) -> Result<(), QueryObligationDenial> {
        let mut no_effect = false;
        loop {
            let Some(frame) = self
                .history()
                .state()
                .journal
                .as_ref()
                .and_then(|journal| journal.staged.first().cloned())
            else {
                break;
            };
            if !force && !medium.staged_publication_settled(&frame) {
                break;
            }
            match medium.advance_publication(request, &frame) {
                QueryObligationPublicationOutcome::Committed(proof) => {
                    self.cutover(frame, proof, medium, true)?;
                }
                QueryObligationPublicationOutcome::ProvenNoEffect(proof) => {
                    Self::admit_subject(proof.subject(), medium, &frame)?;
                    medium.acknowledge_no_effect(proof)?;
                    self.history()
                        .state()
                        .journal
                        .as_mut()
                        .expect("staged original journal")
                        .staged
                        .remove(0);
                    no_effect = true;
                }
                QueryObligationPublicationOutcome::Pending
                | QueryObligationPublicationOutcome::Staged => {
                    if !force {
                        break;
                    }
                    request
                        .consult()
                        .map_err(QueryObligationDenial::Execution)?;
                    std::thread::yield_now();
                }
                // The frame cannot commit at its position: a frame staged
                // before it had no effect. Nothing of it was submitted.
                QueryObligationPublicationOutcome::Refused(
                    QueryObligationDenial::PrefixMismatch,
                ) => {
                    self.drop_staged(&frame, false);
                    no_effect = true;
                }
                QueryObligationPublicationOutcome::Refused(cause) => return Err(cause),
                QueryObligationPublicationOutcome::Unresolved => {
                    return Err(QueryObligationDenial::PublicationUnresolved)
                }
            }
        }
        if no_effect {
            return Err(QueryObligationDenial::PublicationNoEffect);
        }
        Ok(())
    }

    /// Stages `record` after every frame staged so far. A medium that cannot
    /// stage it publishes it, and its frames settle from their receipts.
    pub fn stage(
        &self,
        medium: &dyn QueryObligationsMedium,
        record: impl Into<QueryObligationRecord>,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryObligationDenial> {
        self.stage_scoped(medium, record, None, request)
    }

    /// `stage` for a record scoped to a durable product branch incarnation.
    /// A frame refused before submission, or proven to have had no effect,
    /// leaves the stage's tail, so the stage never holds a frame that cannot
    /// commit at its position.
    pub fn stage_scoped(
        &self,
        medium: &dyn QueryObligationsMedium,
        record: impl Into<QueryObligationRecord>,
        branch: Option<worth_foundational::facade::DurableProductBranchIncarnation>,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryObligationDenial> {
        self.settle_staged(medium, request, false)?;
        self.finish_single_pending(medium, request)?;
        request
            .consult()
            .map_err(QueryObligationDenial::Execution)?;
        let frame = self
            .history()
            .state()
            .journal
            .as_mut()
            .ok_or(QueryObligationDenial::SupportUnavailable)?
            .prepare_staged(record.into(), branch)?;
        match medium.stage_publication(request, &frame) {
            QueryObligationPublicationOutcome::Staged => Ok(()),
            QueryObligationPublicationOutcome::Committed(proof) => {
                // Published on its own, so every frame staged before it is
                // durable ahead of it: settle them, then cut it over.
                self.settle_staged_before(medium, request, frame.position())?;
                self.cutover(frame, proof, medium, true)
            }
            QueryObligationPublicationOutcome::ProvenNoEffect(proof) => {
                Self::admit_subject(proof.subject(), medium, &frame)?;
                medium.acknowledge_no_effect(proof)?;
                self.drop_staged(&frame, true);
                Err(QueryObligationDenial::PublicationNoEffect)
            }
            QueryObligationPublicationOutcome::Refused(QueryObligationDenial::PrefixMismatch) => {
                self.drop_staged(&frame, true);
                Err(QueryObligationDenial::PrefixMismatch)
            }
            // Its fate arrives through ordinary settlement.
            _ => self.settle_staged(medium, request, true),
        }
    }

    /// Removes `frame` from the stage: its last entry when `tail`, else its
    /// first. A frame elsewhere stays.
    fn drop_staged(&self, frame: &QueryObligationFrame, tail: bool) {
        let mut state = self.history().state();
        let Some(journal) = state.journal.as_mut() else {
            return;
        };
        if tail && journal.staged.last() == Some(frame) {
            journal.staged.pop();
        } else if !tail && journal.staged.first() == Some(frame) {
            journal.staged.remove(0);
        }
    }

    fn settle_staged_before(
        &self,
        medium: &dyn QueryObligationsMedium,
        request: &ExecutionRequest<'_, '_>,
        position: u64,
    ) -> Result<(), QueryObligationDenial> {
        loop {
            let Some(frame) = self
                .history()
                .state()
                .journal
                .as_ref()
                .and_then(|journal| journal.staged.first().cloned())
                .filter(|frame| frame.position() < position)
            else {
                return Ok(());
            };
            match medium.advance_publication(request, &frame) {
                QueryObligationPublicationOutcome::Committed(proof) => {
                    self.cutover(frame, proof, medium, true)?;
                }
                QueryObligationPublicationOutcome::Refused(cause) => return Err(cause),
                _ => return Err(QueryObligationDenial::PublicationUnresolved),
            }
        }
    }
}

impl QueryObligationHistory {
    /// Managed-run rows as they read once every staged frame commits.
    pub fn prepared_managed_run_obligations(
        &self,
    ) -> Result<Vec<QueryManagedRunObligation>, QueryObligationDenial> {
        Ok(self
            .state()
            .journal
            .as_ref()
            .ok_or(QueryObligationDenial::SupportUnavailable)?
            .prepared_ledger()?
            .managed_runs()
            .cloned()
            .collect())
    }
}
