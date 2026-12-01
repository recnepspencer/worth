//! The live allocator and original pending frame stay with the admitted fold.
use super::journal::*;
use worth_foundational::facade::DurableProductBranchIncarnation;
pub struct QueryObligationJournalState {
    pub ledger: QueryObligationLedger,
    generations: QueryObligationPublicationGenerations,
    pub pending: Option<QueryObligationFrame>,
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
            interpretation_transfer: None,
            ended_incarnation: None,
        }
    }
    pub fn from_cold_fold(
        ledger: QueryObligationLedger,
        ended: QueryEndedIncarnation,
    ) -> Self {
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
        if self.pending.is_some() {
            return Err(QueryObligationDenial::PublicationPending);
        }
        self.pending = Some(self.ledger.prepare_scoped(
            record.into(),
            branch,
            &mut self.generations,
        )?);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use worth_foundational::facade::{CanonicalDigestId, HomeIdentity};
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
