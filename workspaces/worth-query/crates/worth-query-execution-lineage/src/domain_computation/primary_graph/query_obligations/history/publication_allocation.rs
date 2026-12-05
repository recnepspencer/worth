//! The live allocator and original pending frame stay with the admitted fold.
use super::journal::*;
use worth_foundational::facade::DurableProductBranchIncarnation;
pub struct QueryObligationJournalState {
    pub ledger: QueryObligationLedger,
    generations: QueryObligationPublicationGenerations,
    pub pending: Option<QueryObligationFrame>,
    /// Frames staged to ride in the Home's next WAL member, in journal order.
    /// None is admitted to `ledger` before its real receipt.
    pub staged: Vec<QueryObligationFrame>,
    pub interpretation_transfer: Option<super::original_transfer::PendingInterpretationTransfer>,
    /// Held from the cold fold until every row the ended incarnation retained
    /// is cold-released; never present during service.
    pub ended_incarnation: Option<QueryEndedIncarnation>,
}
impl QueryObligationJournalState {
    pub fn from_ledger(ledger: QueryObligationLedger) -> Self {
        let generations = QueryObligationPublicationGenerations::from_journal(&ledger);
        Self {
            ledger,
            generations,
            pending: None,
            staged: Vec::new(),
            interpretation_transfer: None,
            ended_incarnation: None,
        }
    }
    pub fn from_cold_fold(ledger: QueryObligationLedger, ended: QueryEndedIncarnation) -> Self {
        Self {
            ended_incarnation: Some(ended),
            ..Self::from_ledger(ledger)
        }
    }
    pub fn prepare_pending(
        &mut self,
        record: impl Into<QueryObligationRecord>,
    ) -> Result<(), QueryObligationDenial> {
        self.prepare_scoped(record, None)
    }
    pub fn prepare_scoped(
        &mut self,
        record: impl Into<QueryObligationRecord>,
        branch: Option<DurableProductBranchIncarnation>,
    ) -> Result<(), QueryObligationDenial> {
        if self.pending.is_some() || !self.staged.is_empty() {
            return Err(QueryObligationDenial::PublicationPending);
        }
        self.pending = Some(self.ledger.prepare_scoped(
            record.into(),
            branch,
            &mut self.generations,
        )?);
        Ok(())
    }
    /// The ledger as it reads once every staged frame commits. A preparation
    /// view only: the admitted ledger changes only from real receipts.
    pub fn prepared_ledger(&self) -> Result<QueryObligationLedger, QueryObligationDenial> {
        let mut prepared = self.ledger.clone();
        for frame in &self.staged {
            prepared.readmit(frame.clone())?;
        }
        Ok(prepared)
    }
    /// The admitted ledger with the leading staged frames `committed` proves
    /// durable folded on, in journal order: an observation of durable rows
    /// only. The first frame not proven committed ends the fold. With no
    /// committed staged frame the admitted ledger is borrowed, so an
    /// observation costs nothing in the size of what the ledger holds.
    pub fn durable_ledger(
        &self,
        committed: impl Fn(&QueryObligationFrame) -> bool,
    ) -> std::borrow::Cow<'_, QueryObligationLedger> {
        let mut durable = std::borrow::Cow::Borrowed(&self.ledger);
        for frame in &self.staged {
            if !committed(frame) {
                break;
            }
            // Readmission validates before it applies anything.
            if durable.to_mut().readmit(frame.clone()).is_err() {
                break;
            }
        }
        durable
    }
    /// Prepares `record`, scoped to `branch` when given, after every staged
    /// frame and stages it.
    pub fn prepare_staged(
        &mut self,
        record: QueryObligationRecord,
        branch: Option<DurableProductBranchIncarnation>,
    ) -> Result<QueryObligationFrame, QueryObligationDenial> {
        if self.pending.is_some() {
            return Err(QueryObligationDenial::PublicationPending);
        }
        let frame =
            self.prepared_ledger()?
                .prepare_scoped(record, branch, &mut self.generations)?;
        self.staged.push(frame.clone());
        Ok(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use worth_foundational::facade::HomeIdentity;
    use worth_foundational_identities::facade::CanonicalDigestId;
    #[test]
    fn a_pending_publication_keeps_its_original_frame_and_does_not_allocate_a_replacement() {
        let home = HomeIdentity::from_observed_bytes([1; 16]).unwrap();
        let mut state =
            QueryObligationJournalState::from_ledger(QueryObligationLedger::empty(home));
        state
            .prepare_pending(QueryProgramSupportRecord::Install {
                revision: CanonicalDigestId::new([1; 32]),
            })
            .unwrap();
        let original = state.pending.clone().unwrap();
        assert_eq!(
            state.prepare_pending(QueryProgramSupportRecord::Install {
                revision: CanonicalDigestId::new([2; 32])
            }),
            Err(QueryObligationDenial::PublicationPending)
        );
        assert_eq!(state.pending.as_ref(), Some(&original));
        assert_eq!(state.ledger.position(), 0);
        // This value-only test inspects pending DATA. It claims no physical
        // completion or no-effect; only those witnesses can discharge it.
    }
}
