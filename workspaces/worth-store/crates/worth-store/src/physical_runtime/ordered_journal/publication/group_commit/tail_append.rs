//! Appending at a journal's tail: the caller names no position, so
//! concurrent appenders to one journal never collide on one. Each append
//! joins the runtime's WAL group commit and commits at the position its
//! cohort's leader assigns under the held Home journal writer.
use super::*;

#[expect(
    clippy::result_large_err,
    reason = "Shares the positioned-bundle failure contract"
)]
impl OrderedJournal<'_> {
    /// Appends `append` at this journal's tail, waiting out a busy Home
    /// journal writer for at most the append's deadline. The receipt names
    /// the position the append committed at.
    ///
    /// Concurrent tail appends to one journal never refuse each other: a
    /// cohort carries them at consecutive positions in queue order, and an
    /// append its cohort cannot carry is assigned again in the next cohort.
    /// To commit only at a position the caller observed, stage it in an
    /// [`OrderedJournalBundle`] instead; a stale position is refused with
    /// `PositionConflict` before any effect.
    pub fn append_at_tail(
        &self,
        append: OrderedJournalTailAppend,
    ) -> Result<OrderedJournalPublished, OrderedJournalBundleFailure> {
        self.append_queued(append, None)
    }

    /// `append_at_tail` retaining the original request's controls.
    pub fn append_at_tail_in(
        &self,
        append: OrderedJournalTailAppend,
        interruption: worth_execution::ExecutionInterruptionView,
    ) -> Result<OrderedJournalPublished, OrderedJournalBundleFailure> {
        self.append_queued(append, Some(Arc::new(interruption)))
    }

    fn append_queued(
        &self,
        append: OrderedJournalTailAppend,
        interruption: Interruption,
    ) -> Result<OrderedJournalPublished, Failure> {
        let bytes = append.payload_bytes();
        if bytes == 0 {
            return Err(Failure::Staging(OrderedJournalBundleDenial::EmptyPayload));
        }
        let deadline = append.deadline();
        let entries = QueuedEntries::AtTail(self.name, append);
        let published = self.runtime.publish_queued(
            entries,
            WalCommitRequirement::StoreDefault,
            deadline,
            bytes,
            interruption,
        )?;
        let [(_, receipt)] = published.entries() else {
            unreachable!("a tail append publishes exactly its one entry");
        };
        Ok(*receipt)
    }
}
