//! One serialized original publication, with no support-state lock across IO.
use super::*;
use journal::*;
use worth_execution::ExecutionRequest;

pub struct QueryObligationPublication<'a> {
    lifecycle: &'a QueryObligationHistory,
    _driver: super::publication_driver::PublicationGuard<'a>,
}

impl QueryObligationHistory {
    pub fn lock_publication(
        &self,
    ) -> Result<QueryObligationPublication<'_>, QueryObligationDenial> {
        // Admission belongs to this journal owner. A competing synchronous
        // caller waits for the current original instead of receiving a retry
        // instruction. The driver holds no journal-state lock while doing IO.
        let guard = self.publication_driver.enter();
        Ok(QueryObligationPublication {
            lifecycle: self,
            _driver: guard,
        })
    }
}
impl QueryObligationPublication<'_> {
    pub(super) const fn history(&self) -> &QueryObligationHistory {
        self.lifecycle
    }
    /// Advance the staged prefix before a custody decision, keeping this
    /// driver held through the caller's retirement handoff.
    pub fn settle_branch_prefix(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryObligationDenial> {
        if let Some(medium) = self.lifecycle.medium.get() {
            match self.settle_staged(medium.as_ref(), request, true) {
                Ok(()) | Err(QueryObligationDenial::PublicationNoEffect) => {}
                Err(cause) => return Err(cause),
            }
            match self.finish_single_pending(medium.as_ref(), request) {
                Ok(()) | Err(QueryObligationDenial::PublicationNoEffect) => {}
                Err(cause) => return Err(cause),
            }
        }
        Ok(())
    }

    /// This carrier owns the original driver, never the token-state lock.
    /// Staged frames settle first, publishing the Home's stage if they must.
    pub fn finish_pending(
        &self,
        medium: &dyn QueryObligationsMedium,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryObligationDenial> {
        self.settle_staged(medium, request, true)?;
        self.finish_single_pending(medium, request)
    }
    /// Settles the single pending frame; staged frames are left as they are.
    pub fn finish_single_pending(
        &self,
        medium: &dyn QueryObligationsMedium,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryObligationDenial> {
        let Some(frame) = self
            .lifecycle
            .state()
            .journal
            .as_ref()
            .and_then(|journal| journal.pending.clone())
        else {
            return Ok(());
        };
        loop {
            match medium.advance_publication(request, &frame) {
                QueryObligationPublicationOutcome::Committed(proof) => {
                    return self.cutover(frame, proof, medium, false);
                }
                QueryObligationPublicationOutcome::ProvenNoEffect(proof) => {
                    Self::admit_subject(proof.subject(), medium, &frame)?;
                    medium.acknowledge_no_effect(proof)?;
                    let prune_pins = matches!(
                        frame.record(),
                        QueryObligationRecord::OutputDemand(
                            QueryOutputDemandRecord::Retain(_)
                                | QueryOutputDemandRecord::Links { .. }
                        ) | QueryObligationRecord::OutputSource(QueryOutputSourceRecord::Retain(_))
                    );
                    {
                        let mut state = self.lifecycle.state();
                        if let Some(transfer) = state
                            .journal
                            .as_ref()
                            .and_then(|journal| journal.interpretation_transfer.as_ref())
                        {
                            transfer.validate(&state, &frame)?;
                        }
                        if let Some(transfer) = state
                            .journal
                            .as_mut()
                            .expect("original pending journal")
                            .interpretation_transfer
                            .take()
                        {
                            transfer.no_effect(&mut state);
                        }
                        if let QueryObligationRecord::OutputDemand(
                            QueryOutputDemandRecord::Retain(row),
                        ) = frame.record()
                        {
                            state.demand_lifecycles.remove(&row.acquire_position);
                        }
                        state
                            .journal
                            .as_mut()
                            .expect("original pending journal")
                            .pending = None;
                    }
                    if prune_pins {
                        self.lifecycle.prune_attached_obligation_basis_pins();
                    }
                    return Err(QueryObligationDenial::PublicationNoEffect);
                }
                QueryObligationPublicationOutcome::Pending
                | QueryObligationPublicationOutcome::Staged => {
                    request
                        .consult()
                        .map_err(QueryObligationDenial::Execution)?;
                    std::thread::yield_now();
                }
                QueryObligationPublicationOutcome::Refused(cause) => return Err(cause),
                QueryObligationPublicationOutcome::Unresolved => {
                    return Err(QueryObligationDenial::PublicationUnresolved)
                }
            }
        }
    }
    pub(super) fn admit_subject(
        subject: &worth_proof::HomeQueryObligationSubject,
        medium: &dyn QueryObligationsMedium,
        frame: &QueryObligationFrame,
    ) -> Result<(), QueryObligationDenial> {
        subject
            .admit_to(medium.authority())
            .map_err(|cause| match cause {
                worth_proof::HomeIncarnationDenial::ForeignHome => {
                    QueryObligationDenial::ForeignHome
                }
                worth_proof::HomeIncarnationDenial::StaleIncarnation => {
                    QueryObligationDenial::StaleIncarnation
                }
            })?;
        if subject.position() != frame.position()
            || subject.payload_digest() != frame.payload_digest()
        {
            return Err(QueryObligationDenial::PrefixMismatch);
        }
        Ok(())
    }
    pub(super) fn cutover(
        &self,
        frame: QueryObligationFrame,
        proof: worth_proof::DurablyCommitted<worth_proof::CommittedHomeQueryObligation>,
        medium: &dyn QueryObligationsMedium,
        staged: bool,
    ) -> Result<(), QueryObligationDenial> {
        let prune_pins = matches!(
            frame.record(),
            QueryObligationRecord::OutputDemand(QueryOutputDemandRecord::Discharge { .. })
                | QueryObligationRecord::OutputSource(QueryOutputSourceRecord::Discharge { .. })
        ) || matches!(
            frame.record(),
            QueryObligationRecord::OutputSource(QueryOutputSourceRecord::Retain(row))
                if row.discovery_recipe.is_none()
        );
        let result = proof.consume(|publication| {
            Self::admit_subject(publication.subject(), medium, &frame)?;
            let mut state = self.lifecycle.state();
            if let Some(transfer) = state
                .journal
                .as_ref()
                .filter(|_| !staged)
                .and_then(|journal| journal.interpretation_transfer.as_ref())
            {
                transfer.validate(&state, &frame)?;
            }
            state
                .journal
                .as_mut()
                .expect("prepared original journal")
                .ledger
                .readmit(frame.clone())?;
            if staged {
                let journal = state.journal.as_mut().expect("prepared original journal");
                debug_assert_eq!(journal.staged.first(), Some(&frame));
                journal.staged.remove(0);
                return Ok(());
            }
            if let Some(transfer) = state
                .journal
                .as_mut()
                .expect("prepared original journal")
                .interpretation_transfer
                .take()
            {
                transfer.committed(&mut state);
            }
            if let QueryObligationRecord::ProgramSupport(QueryProgramSupportRecord::Status {
                revision,
                after,
                ..
            }) = frame.record()
                && let Some((_, entry)) = state
                    .entries
                    .iter_mut()
                    .find(|(known, _)| known.as_bytes() == revision.bytes())
            {
                entry.status = *after;
            }
            if let QueryObligationRecord::OutputDemand(QueryOutputDemandRecord::Discharge {
                acquire_position,
            }) = frame.record()
            {
                state.demand_lifecycles.remove(acquire_position);
            }
            state
                .journal
                .as_mut()
                .expect("prepared original journal")
                .pending = None;
            Ok(())
        });
        if result.is_ok() && prune_pins {
            self.lifecycle.prune_attached_obligation_basis_pins();
        }
        result
    }
    pub fn publish(
        &self,
        medium: &dyn QueryObligationsMedium,
        record: impl Into<QueryObligationRecord>,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryObligationDenial> {
        self.publish_record(medium, record.into(), request)
    }
    fn publish_record(
        &self,
        medium: &dyn QueryObligationsMedium,
        record: QueryObligationRecord,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryObligationDenial> {
        self.finish_pending(medium, request)?;
        request
            .consult()
            .map_err(QueryObligationDenial::Execution)?;
        {
            let mut state = self.lifecycle.state();
            state
                .journal
                .as_mut()
                .ok_or(QueryObligationDenial::SupportUnavailable)?
                .prepare_pending(record)?;
        }
        self.finish_pending(medium, request)
    }
}
